// SPDX-License-Identifier: AGPL-3.0-or-later

//! Extensions in the server (EXT-02): who a hook calls, waiting hooks over
//! a crash, schedules, and when one is paused.

use rt_store::extensions::{self, NewExtension};
use rt_store::rusqlite::Transaction;
use rt_store::server_extensions::{self as rows, Problem, ProblemKind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Store, StoreError, now_secs};
use serde_json::json;

struct World {
    dir: tempfile::TempDir,
    store: Store,
    alice: i64,
    bob: i64,
}

fn new(id: &str, hooks: &[&str], wasm: &str) -> NewExtension {
    let mut needs = vec![rows::SERVER.to_string()];
    needs.extend(hooks.iter().map(|h| h.to_string()));
    NewExtension {
        id: id.into(),
        name: id.to_uppercase(),
        version: "1.0.0".into(),
        description: String::new(),
        author: String::new(),
        every_minutes: hooks.contains(&rows::SCHEDULE).then_some(10),
        needs,
        code: String::new(),
        server: Some(wasm.into()),
        st: None,
    }
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let (alice, bob) = store
        .write(Durability::Full, |tx| {
            Ok((
                users::create(tx, "alice", None, Role::User)?.unwrap().id,
                users::create(tx, "bob", None, Role::User)?.unwrap().id,
            ))
        })
        .await
        .unwrap();
    World {
        dir,
        store,
        alice,
        bob,
    }
}

impl World {
    async fn w<R: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> rt_store::Result<R> + Send + 'static,
    ) -> R {
        self.store.write(Durability::Full, f).await.unwrap()
    }

    /// Installs it and turns it on for Alice.
    async fn on(&self, e: NewExtension) {
        let u = self.alice;
        self.w(move |tx| {
            let old = extensions::get(tx, u, &e.id).map_or(0, |v| v.rev);
            extensions::install(tx, u, &e, old)?;
            set(tx, u, &e.id, true)
        })
        .await
    }
}

fn set(tx: &Transaction<'_>, user: i64, id: &str, on: bool) -> rt_store::Result<()> {
    let e = extensions::get(tx, user, id)?;
    extensions::set_enabled(tx, user, id, on, &e.needs, e.user_rev).map(drop)
}

fn problem(kind: ProblemKind) -> Problem {
    Problem {
        kind,
        event: "route".into(),
        detail: "x".into(),
        at: 1,
    }
}

#[tokio::test]
async fn a_hook_calls_who_asked_for_it_and_was_allowed() {
    let w = world().await;
    let (alice, bob) = (w.alice, w.bob);
    w.on(new("b", &[rows::AFTER_REPLY], "1")).await;
    w.on(new("a", &[rows::AFTER_REPLY, rows::IMPORT], "1"))
        .await;
    w.on(new("c", &[], "1")).await;
    let called = move |user: i64, hook: &'static str| {
        let store = w.store.clone();
        async move {
            let all = store.read(move |c| rows::with_hook(c, user, hook)).await;
            all.unwrap().into_iter().map(|e| e.id).collect::<Vec<_>>()
        }
    };
    assert_eq!(called(alice, rows::AFTER_REPLY).await, ["a", "b"]);
    assert_eq!(called(alice, rows::IMPORT).await, ["a"]);
    assert!(called(bob, rows::AFTER_REPLY).await.is_empty());
}

#[tokio::test]
async fn an_update_that_needs_more_waits_for_the_user() {
    let w = world().await;
    let u = w.alice;
    w.on(new("a", &[rows::IMPORT], "1")).await;
    let queued = |w: &World| {
        let store = w.store.clone();
        async move {
            let q = move |tx: &Transaction<'_>| rows::queue(tx, u, rows::IMPORT, &json!({}));
            store.write(Durability::Full, q).await.unwrap()
        }
    };
    assert_eq!(queued(&w).await, 1);
    w.w(move |tx| {
        let rev = extensions::get(tx, u, "a")?.rev;
        extensions::install(tx, u, &new("a", &[rows::IMPORT, "net:x.test"], "2"), rev)
    })
    .await;
    assert_eq!(queued(&w).await, 0);
    // What waited from before the update does not run either.
    assert_eq!(w.w(rows_claim).await, None);
    let refused = w
        .store
        .read(move |c| rows::require(c, u, "a", rows::IMPORT))
        .await;
    assert!(matches!(refused, Err(StoreError::ExtensionRefused { .. })));
}

fn rows_claim(tx: &Transaction<'_>) -> rt_store::Result<Option<rows::Task>> {
    rows::claim(tx)
}

#[tokio::test]
async fn hooks_of_one_extension_run_in_order_and_one_at_a_time() {
    let w = world().await;
    let u = w.alice;
    w.on(new("a", &[rows::IMPORT], "1")).await;
    w.on(new("b", &[rows::IMPORT], "1")).await;
    w.w(move |tx| {
        for n in 1..=2 {
            rows::queue(tx, u, rows::IMPORT, &json!({ "n": n }))?;
        }
        Ok(())
    })
    .await;
    let first = w.w(rows_claim).await.unwrap();
    let second = w.w(rows_claim).await.unwrap();
    assert_ne!(first.extension, second.extension);
    assert_eq!(
        (&first.input["n"], &second.input["n"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(w.w(rows_claim).await, None, "both are busy");
    w.w(move |tx| rows::done(tx, first.id)).await;
    let third = w.w(rows_claim).await.unwrap();
    assert_eq!(
        (third.extension, third.input["n"].clone()),
        (first.extension, json!(2))
    );
    // Turned off while it waits: dropped.
    let id = second.extension.clone();
    w.w(move |tx| {
        set(tx, u, &id, false)?;
        rows::done(tx, second.id)
    })
    .await;
    assert_eq!(w.w(rows_claim).await, None);
}

#[tokio::test]
async fn a_hook_cut_off_by_a_crash_is_reported_and_not_run_again() {
    let mut w = world().await;
    let u = w.alice;
    w.on(new("a", &[rows::IMPORT], "1")).await;
    w.w(move |tx| {
        rows::queue(tx, u, rows::IMPORT, &json!({ "n": 1 }))?;
        rows::queue(tx, u, rows::IMPORT, &json!({ "n": 2 }))
    })
    .await;
    assert_eq!(w.w(rows_claim).await.unwrap().input["n"], 1);
    // The server ends here, without `done`.
    drop(w.store);
    w.store = Store::open(w.dir.path()).unwrap();
    assert_eq!(w.w(|tx| rows::drop_interrupted(tx)).await, 1);
    let e = w.store.read(move |c| extensions::get(c, u, "a")).await;
    let p = e.unwrap().problem.unwrap();
    assert_eq!(
        (p.kind, p.event.as_str()),
        (ProblemKind::Interrupted, "import")
    );
    assert_eq!(w.w(rows_claim).await.unwrap().input["n"], 2, "it never ran");
}

#[tokio::test]
async fn a_schedule_runs_once_however_late() {
    let w = world().await;
    let u = w.alice;
    w.on(new("a", &[rows::SCHEDULE], "1")).await;
    let now = now_secs();
    let due = move |at: i64| move |tx: &Transaction<'_>| rows::queue_due(tx, at);
    assert_eq!(w.w(due(now)).await, 0, "not before its time");
    let late = now + 30 * 24 * 60 * 60;
    let waiting = w.store.read(move |c| rows::any_waiting(c, late)).await;
    assert!(waiting.unwrap());
    assert_eq!(w.w(due(late)).await, 1);
    assert_eq!(w.w(due(late)).await, 0);
    // The next one is due while this one still waits.
    assert_eq!(w.w(due(late + 601)).await, 0);
    let task = w.w(rows_claim).await.unwrap();
    assert_eq!(task.hook, rows::SCHEDULE);
    w.w(move |tx| rows::done(tx, task.id)).await;
    assert_eq!(w.w(due(late + 1300)).await, 1);
    w.w(move |tx| set(tx, u, "a", false)).await;
    assert_eq!(w.w(due(late + 9000)).await, 0);
}

#[tokio::test]
async fn three_failures_in_a_row_pause_it() {
    let w = world().await;
    let u = w.alice;
    w.on(new("a", &[], "1")).await;
    let hash = w.store.read(|c| rows::code(c, "a")).await.unwrap();
    let hash = hash.unwrap().0;
    let report = |found: Option<ProblemKind>, hash: &str| {
        let (hash, found) = (hash.to_string(), found.map(problem));
        w.w(move |tx| rows::report(tx, u, "a", Some(&hash), found.as_ref()))
    };
    let state = || async {
        let e = w.store.read(move |c| extensions::get(c, u, "a")).await;
        let e = e.unwrap();
        (e.paused, e.problem.map(|p| p.kind))
    };
    assert!(!report(None, &hash).await, "nothing to say, no event");
    for kind in [ProblemKind::Crashed, ProblemKind::Timeout] {
        assert!(report(Some(kind), &hash).await);
    }
    report(Some(ProblemKind::Said), &hash).await;
    assert_eq!(state().await, (false, Some(ProblemKind::Said)));
    for _ in 0..2 {
        report(Some(ProblemKind::Memory), &hash).await;
    }
    // Of a version that is gone.
    assert!(!report(Some(ProblemKind::Memory), "old").await);
    assert_eq!(state().await, (false, Some(ProblemKind::Memory)));
    report(Some(ProblemKind::Unusable), &hash).await;
    assert_eq!(state().await, (true, Some(ProblemKind::Unusable)));
    // A call that was still running does not lift it.
    report(None, &hash).await;
    assert_eq!(state().await, (true, Some(ProblemKind::Unusable)));
    w.w(move |tx| rows::restart(tx, u, "a")).await;
    assert_eq!(state().await, (false, None));

    for _ in 0..rows::MAX_FAILURES {
        report(Some(ProblemKind::Crashed), &hash).await;
    }
    assert!(state().await.0);
    w.on(new("a", &[], "2")).await;
    assert_eq!(state().await, (false, None), "a new version starts fresh");
}
