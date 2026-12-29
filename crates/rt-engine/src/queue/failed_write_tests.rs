// SPDX-License-Identifier: AGPL-3.0-or-later

//! A job whose start or end cannot be saved costs that job only (#1028).

use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;

use rt_core::settings::Scope;
use rt_gen::fake::FakeKobold;
use rt_store::Store;
use rt_store::conversation as conv;
use rt_store::generations::{End, GenView};
use rt_store::settings;

use super::panic_tests::{Breaks, NoTools, When, two_replies};
use super::*;

/// Two queued replies on one connection. The store refuses to give the first
/// one any status in `refused`.
struct Refuses {
    _dir: tempfile::TempDir,
    _fake: FakeKobold,
    engine: Engine,
    host: Arc<Breaks>,
    queue: tokio::task::JoinHandle<()>,
    user: i64,
    first: i64,
    second: i64,
}

impl Refuses {
    async fn new(refused: &'static str) -> Refuses {
        Refuses::queued_with(refused, "").await
    }

    /// `sql` runs before the queue starts.
    async fn queued_with(refused: &'static str, sql: &'static str) -> Refuses {
        let fake =
            FakeKobold::start_script(&[&["Fi", "ne."], &["Fine."]], Duration::from_millis(5)).await;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let url = fake.url();
        let (user, first, second) = store
            .write(Durability::Full, move |tx| {
                let (user, [first, second]) = two_replies(tx, &url)?;
                tx.execute_batch(&format!(
                    "CREATE TRIGGER probe BEFORE UPDATE ON generations
                     WHEN NEW.id = {} AND NEW.status IN ({refused}) AND OLD.status != NEW.status
                     BEGIN SELECT RAISE(ABORT, 'probe'); END;",
                    first.id
                ))?;
                tx.execute_batch(sql)?;
                Ok((user, first.id, second.id))
            })
            .await
            .unwrap();
        let host = Breaks::new(When::Never);
        let engine = Engine::new(store, Arc::default(), host.clone(), Arc::new(NoTools));
        let queue = spawn(engine.clone());
        let r = Refuses {
            _dir: dir,
            _fake: fake,
            engine,
            host,
            queue,
            user,
            first,
            second,
        };
        r.until(r.second, "done").await;
        r
    }

    async fn job(&self, id: i64) -> GenView {
        let user = self.user;
        let job = self.engine.store.read(move |c| gens::get(c, user, id));
        job.await.unwrap()
    }

    /// Less than `POLL`, so nothing here waits for the queue's own check.
    async fn until(&self, id: i64, status: &str) {
        let there = async {
            while self.job(id).await.status != status || self.engine.queue.busy() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let came = tokio::time::timeout(Duration::from_secs(10), there).await;
        let now = self.job(id).await.status;
        assert!(came.is_ok(), "job {id} is {now}, not {status}");
    }

    /// The first job ended like this, and its message says the same.
    async fn assert_first(&self, status: &str, message: &str, text: &str) {
        let (user, g) = (self.user, self.job(self.first).await);
        assert_eq!((&*g.status, &*g.output), (status, text));
        let id = g.message_id.unwrap();
        let m = self.engine.store.read(move |c| conv::message(c, user, id));
        let m = m.await.unwrap();
        assert_eq!((&*m.status, &*m.parts[0].content), (message, text));
    }

    async fn stop(&self) {
        assert!(!self.engine.queue.cancel(self.first), "nobody holds it");
        let (queue, user, id) = (self.engine.queue.clone(), self.user, self.first);
        let store = &self.engine.store;
        store
            .write(Durability::Full, move |tx| {
                queue.cancel_stored(tx, user, id)
            })
            .await
            .unwrap();
    }

    /// The store works again.
    async fn repair(&self) {
        let store = &self.engine.store;
        store
            .write(Durability::Full, |tx| {
                Ok(tx.execute_batch("DROP TRIGGER probe")?)
            })
            .await
            .unwrap();
    }

    async fn forgotten(&self) {
        let gone = async {
            while !self.engine.queue.unended.lock().unwrap().is_empty()
                || !self.engine.queue.unstarted.lock().unwrap().is_empty()
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), gone)
            .await
            .expect("it is forgotten");
    }

    /// As if the time to wait before the next try were over.
    fn time_passes(&self) {
        now_due(&self.engine);
        self.engine.queue.wake();
    }
}

/// The store refuses every change to a job, as with a full disk.
async fn refuse_all(engine: &Engine) {
    let sql = "CREATE TRIGGER probe BEFORE UPDATE ON generations
               BEGIN SELECT RAISE(ABORT, 'probe'); END;";
    let refuse = move |tx: &Transaction<'_>| Ok(tx.execute_batch(sql)?);
    engine.store.write(Durability::Full, refuse).await.unwrap();
}

/// As if every wait before another try were over.
fn now_due(engine: &Engine) {
    for u in engine.queue.unended.lock().unwrap().values_mut() {
        u.next = Instant::now();
    }
    for u in engine.queue.unstarted.lock().unwrap().values_mut() {
        u.next = Instant::now();
    }
}

/// The store works again, and it is time for another try.
async fn try_again(engine: &Engine) {
    let repair = |tx: &Transaction<'_>| Ok(tx.execute_batch("DROP TRIGGER probe")?);
    engine.store.write(Durability::Full, repair).await.unwrap();
    now_due(engine);
    end_unended(engine).await;
    assert!(engine.queue.unended.lock().unwrap().is_empty());
}

impl Drop for Refuses {
    fn drop(&mut self) {
        self.queue.abort();
    }
}

/// Only its start is refused, so waiting for the store does not help it.
#[tokio::test]
async fn a_job_that_can_never_start_ends_and_the_next_one_runs() {
    let r = Refuses::new("'running'").await;
    for tries in 1..START_TRIES {
        assert_eq!(r.job(r.first).await.status, "queued");
        // Until its wait is over it is not even prepared.
        r.engine.queue.wake();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(r.host.prepared.load(SeqCst), 1 + tries as usize);
        r.time_passes();
        let tried = async {
            while r.host.prepared.load(SeqCst) == 1 + tries as usize || r.engine.queue.busy() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), tried)
            .await
            .expect("another try");
    }
    r.until(r.first, "error").await;
    r.assert_first("error", "error", "").await;
    let error = r.job(r.first).await.error.unwrap();
    assert!(error.contains("internal error"), "{error}");
    assert!(r.engine.queue.unstarted.lock().unwrap().is_empty());
}

/// The store takes no write to any job for a while, longer than a job at
/// fault would get.
#[tokio::test]
async fn queued_replies_run_once_the_store_works_again() {
    let fake = FakeKobold::start_script(&[&["Fine."], &["Fine."]], Duration::from_millis(5)).await;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let url = fake.url();
    let (user, jobs) = store
        .write(Durability::Full, move |tx| two_replies(tx, &url))
        .await
        .unwrap();
    let host = Breaks::new(When::Never);
    let engine = Engine::new(store, Arc::default(), host.clone(), Arc::new(NoTools));
    refuse_all(&engine).await;
    let queue = spawn(engine.clone());
    let until = async |what: &str, done: &dyn Fn() -> bool| {
        let there = async {
            while !done() || engine.queue.busy() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let came = tokio::time::timeout(Duration::from_secs(10), there).await;
        assert!(came.is_ok(), "{what}");
    };
    for tries in 1..=START_TRIES as usize + 2 {
        until("each was tried", &|| {
            host.prepared.load(SeqCst) == 2 * tries
        })
        .await;
        for g in &jobs {
            assert_eq!(super::tests::status(&engine, user, g.id).await, "queued");
        }
        if tries < START_TRIES as usize + 2 {
            now_due(&engine);
            engine.queue.wake();
        }
    }
    let repair = |tx: &Transaction<'_>| Ok(tx.execute_batch("DROP TRIGGER probe")?);
    engine.store.write(Durability::Full, repair).await.unwrap();
    now_due(&engine);
    engine.queue.wake();
    until("both ran", &|| fake.requests().len() == 2).await;
    for g in &jobs {
        let id = g.id;
        let job = engine.store.read(move |c| gens::get(c, user, id)).await;
        let g = job.unwrap();
        assert_eq!((&*g.status, &*g.output), ("done", "Fine."));
        // Its prompt counts turns, and was built for every try.
        let chat = Scope::Chat(g.chat_id.unwrap());
        let vars = engine
            .store
            .read(move |c| settings::value(c, user, chat, "variables"));
        let turn = vars.await.unwrap().unwrap()["turn"].to_string();
        assert_eq!(turn.trim_matches('"'), "1");
    }
    assert!(engine.queue.unstarted.lock().unwrap().is_empty());
    queue.abort();
}

/// There is room to change a job, but not to store what it sends.
#[tokio::test]
async fn a_nearly_full_disk_is_not_the_fault_of_a_job() {
    let (_dir, engine, user, id) = super::tests::just_ran("queued").await;
    // Numbers in no order, since what a job sends is stored compressed.
    let long: String = (1..20_000u64)
        .map(|n| (n.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40).to_string())
        .collect();
    let save = move |tx: &Transaction<'_>| gens::save_request(tx, id, long.as_bytes());
    let store = &engine.store;
    let fill = |tx: &Transaction<'_>| {
        let pages: i64 = tx.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        tx.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))?;
        Ok(())
    };
    store.write(Durability::Full, fill).await.unwrap();
    let full = store.write(Durability::Full, save).await.unwrap_err();
    let small = move |tx: &Transaction<'_>| gens::try_write(tx, id);
    store.write(Durability::Full, small).await.unwrap();

    let job = store.read(move |c| gens::get(c, user, id)).await.unwrap();
    for _ in 0..START_TRIES + 2 {
        crate::run::wait_to_start(&engine, &job, &full).await;
        assert_eq!(super::tests::status(&engine, user, id).await, "queued");
    }
}

/// Failures of the store in between say nothing about the job.
#[test]
fn only_refusals_in_a_row_count_against_a_job() {
    let queue = Queue::default();
    for _ in 0..START_TRIES {
        assert!(queue.could_not_start(1, true));
        assert!(queue.could_not_start(1, false));
    }
    for _ in 1..START_TRIES {
        assert!(queue.could_not_start(1, true));
    }
    assert!(!queue.could_not_start(1, true));
}

/// Its reply waited for an answer, so it has reached the model before.
#[tokio::test]
async fn a_job_that_had_started_before_is_not_kept_waiting() {
    let r = Refuses::queued_with("'running'", "UPDATE generations SET started_at = 1").await;
    r.assert_first("error", "error", "").await;
    assert_eq!(r.host.prepared.load(SeqCst), 2, "each was prepared once");
}

#[tokio::test]
async fn a_job_whose_end_is_refused_ends_with_its_whole_text() {
    let r = Refuses::new("'done'").await;
    r.assert_first("error", "error", "Fine.").await;
    let error = r.job(r.first).await.error.unwrap();
    assert!(error.contains("internal error"), "{error}");
}

/// Not even the error can be saved. The job is not run again, and ends with
/// its whole reply once that works.
#[tokio::test]
async fn a_job_that_cannot_be_ended_waits_and_is_ended_later() {
    let r = Refuses::new("'done', 'error'").await;
    r.engine.queue.wake();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.job(r.first).await.status, "running");

    // Still refused: it goes on waiting, longer than before.
    r.time_passes();
    let waits = async {
        while r.engine.queue.unended.lock().unwrap()[&r.first].wait <= POLL {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), waits)
        .await
        .expect("another try");
    assert_eq!(r.job(r.first).await.status, "running");

    r.repair().await;
    r.time_passes();
    r.until(r.first, "done").await;
    r.assert_first("done", "complete", "Fine.").await;
    r.forgotten().await;
    assert_eq!(r.host.prepared.load(SeqCst), 2, "it did not run again");
}

#[tokio::test]
async fn a_stop_ends_a_job_that_nobody_holds() {
    for refused in ["'running'", "'done', 'error'"] {
        let r = Refuses::new(refused).await;
        r.stop().await;
        let g = r.job(r.first).await;
        assert_eq!(g.status, "cancelled", "{refused}");
        // The second one wrote a reply before its end was refused.
        let wrote = refused.starts_with("'done'");
        assert_eq!(g.output, if wrote { "Fine." } else { "" });
        // The next try finds it ended and leaves it so.
        r.repair().await;
        r.time_passes();
        r.forgotten().await;
        assert_eq!(r.job(r.first).await.status, "cancelled", "{refused}");
    }
}

/// The stop was told that a task would act on it, but the run is over and
/// left its job running.
#[tokio::test]
async fn a_stop_after_a_run_that_could_not_end_its_job_ends_it() {
    let (_dir, engine, user, id) = super::tests::just_ran("running").await;
    assert!(engine.queue.cancel(id));
    let_go(&engine, user, id).await;
    assert_eq!(super::tests::status(&engine, user, id).await, "cancelled");
    assert!(!engine.queue.busy());
}

fn failed_with(error: &str) -> Ending {
    Ending::new(End::Error, "All of it.", "", Some(error.into()), false)
}

#[tokio::test]
async fn a_later_try_keeps_the_text_and_the_reason() {
    let (_dir, engine, user, id) = super::tests::just_ran("running").await;
    let half = move |tx: &Transaction<'_>| gens::flush(tx, id, "All");
    engine.store.write(Durability::Full, half).await.unwrap();
    refuse_all(&engine).await;
    let ending = failed_with("There is no such model.");
    assert!(!crate::run::finish(&engine, user, id, ending).await);
    let_go(&engine, user, id).await;
    // A try that fails forgets nothing either.
    engine
        .queue
        .unended
        .lock()
        .unwrap()
        .get_mut(&id)
        .unwrap()
        .next = Instant::now();
    end_unended(&engine).await;

    try_again(&engine).await;
    let job = engine.store.read(move |c| gens::get(c, user, id)).await;
    let g = job.unwrap();
    assert_eq!(
        (&*g.status, &*g.output, g.error.as_deref()),
        ("error", "All of it.", Some("There is no such model."))
    );
}

/// The stop came while the store refused everything, also its own write.
#[tokio::test]
async fn a_later_try_keeps_that_the_job_was_stopped() {
    let (_dir, engine, user, id) = super::tests::just_ran("running").await;
    refuse_all(&engine).await;
    assert!(engine.queue.cancel(id));
    let ending = failed_with("There is no such model.");
    assert!(!crate::run::finish(&engine, user, id, ending).await);
    let_go(&engine, user, id).await;

    try_again(&engine).await;
    let job = engine.store.read(move |c| gens::get(c, user, id)).await;
    let g = job.unwrap();
    assert_eq!(
        (&*g.status, &*g.output, g.error),
        ("cancelled", "All of it.", None)
    );
}

/// It is whole and waits for the user, so a panic after that ends nothing.
#[tokio::test]
async fn a_job_that_waits_for_an_answer_is_never_given_up() {
    let (_dir, engine, user, id) = super::tests::just_ran("waiting").await;
    refuse_all(&engine).await;
    crate::run::give_up(&engine, user, id).await;
    assert!(engine.queue.unended.lock().unwrap().is_empty());
    assert_eq!(super::tests::status(&engine, user, id).await, "waiting");
}

/// The stop came while the job was being started, and the store refused both.
#[tokio::test]
async fn a_stopped_job_that_could_not_start_does_not_run_later() {
    let (_dir, engine, user, id) = super::tests::just_ran("queued").await;
    refuse_all(&engine).await;
    assert!(engine.queue.could_not_start(id, false));
    assert!(engine.queue.cancel(id));
    let_go(&engine, user, id).await;
    assert_eq!(super::tests::status(&engine, user, id).await, "queued");

    try_again(&engine).await;
    assert_eq!(super::tests::status(&engine, user, id).await, "cancelled");
}
