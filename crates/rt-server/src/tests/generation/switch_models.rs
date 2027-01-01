// SPDX-License-Identifier: AGPL-3.0-or-later

//! KoboldCpp in admin mode (#1197): a connection picks a model, a reply
//! loads it, and everything on one address takes turns.

use rt_gen::fake::{FakeFile, FakeLoad};
use rt_store::generations as gens;

use super::*;

const SMALL: &str = "small.kcpps";
const BIG: &str = "big.gguf";
/// The model KoboldCpp was started with, which is what [`SMALL`] loads.
const FIRST: &str = "initial_model";

fn files() -> [FakeFile; 2] {
    [
        FakeFile::new(SMALL, "Small-7B", 4096),
        FakeFile::new(BIG, "big", 16384),
    ]
}

/// A chat on a KoboldCpp that was started with the small model.
async fn admin(tokens: &[&str], delay_ms: u64, parallel: u32) -> Gen {
    let delay = Duration::from_millis(delay_ms);
    let fake = FakeKobold::start_admin(tokens, delay, &files(), parallel).await;
    let url = fake.url();
    setup_at(fake, &url, json!({})).await
}

impl<F> Gen<F> {
    pub(super) async fn connections(&self) -> Vec<Value> {
        let (_, _, j) = send(&self.h.app, get("/api/connections", None)).await;
        j.as_array().unwrap().clone()
    }

    pub(super) async fn update(&self, op: &str, c: &Value, change: Value) -> (StatusCode, Value) {
        let mut body = change;
        body["op_id"] = json!(op);
        body["base_rev"] = c["rev"].clone();
        let path = format!("/api/connections/{}/update", c["id"]);
        let (s, _, j) = send(&self.h.app, post_local(&path, body)).await;
        (s, j)
    }

    /// Asks for text that belongs to no chat. Gives the job.
    pub(super) async fn text(&self, connection: i64, background: bool) -> i64 {
        let uid = self.me;
        self.text_for(uid, connection, background).await
    }

    pub(super) async fn text_for(&self, uid: i64, connection: i64, background: bool) -> i64 {
        let job = serde_json::from_value(json!({
            "label": "Test", "messages": [{"role": "user", "content": "Hi."}],
            "connection_id": connection, "background": background,
        }))
        .unwrap();
        let store = &self.h.store;
        let queued = store
            .write(Durability::Full, move |tx| {
                Ok(rt_engine::text::queue(tx, uid, "core:test", &job)?.id)
            })
            .await;
        self.h.state.engine.wake();
        queued.unwrap()
    }

    pub(super) async fn new_reply(&self, op: &str) -> i64 {
        let (s, j) = self.generate(op, json!({"kind": "new"})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j["id"].as_i64().unwrap()
    }

    pub(super) async fn loading(&self, id: i64) -> Value {
        self.wait(id, |j| j["progress"]["loading"].is_string())
            .await
    }

    pub(super) async fn error_of(&self, id: i64) -> String {
        let done = self.finished(id).await;
        assert_eq!(done["status"], "error", "{done}");
        done["error"].as_str().unwrap().to_string()
    }
}

impl Gen {
    /// Waits until KoboldCpp was asked for its first load and hangs in it. A
    /// job says that it loads a moment before it asks, and a `come_back` in
    /// between would be lost (#1216).
    async fn hangs_in_load(&self, id: i64) {
        self.loading(id).await;
        for _ in 0..1000 {
            if !self.fake.loads().is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("KoboldCpp was never asked to load for job {id}");
    }

    /// The connection the chat uses, named after the model it found.
    async fn first(&self) -> Value {
        let all = self.connections().await;
        all.into_iter().find(|c| c["name"] == "Small-7B").unwrap()
    }

    /// Picks a model for the chat's connection.
    async fn pick(&self, op: &str, model: &str) -> Value {
        let c = self.first().await;
        let (s, j) = self.update(op, &c, json!({"model": model})).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j
    }

    async fn add(&self, op: &str, name: &str, model: &str) -> i64 {
        let body = json!({"op_id": op, "url": self.fake.url(), "name": name, "model": model});
        let (s, _, j) = send(&self.h.app, post_local("/api/connections", body)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(j["load_model"], model, "{j}");
        j["id"].as_i64().unwrap()
    }
}

#[tokio::test]
async fn the_files_in_the_admin_folder_are_the_models_to_pick() {
    let g = admin(&["Hi."], 1, 1).await;
    let c = g.first().await;
    assert_eq!(c["caps"]["admin"], "on", "{c}");
    assert_eq!(c["caps"]["models"], json!([SMALL, BIG, "initial_model"]));
    assert_eq!(c["load_model"], Value::Null, "nothing is picked: {c}");
    let (s, _, j) = send(
        &g.h.app,
        post_local("/api/connections/probe", json!({"url": g.fake.url()})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["caps"]["models"], c["caps"]["models"]);
}

#[tokio::test]
async fn a_model_that_is_not_in_the_folder_cannot_be_picked() {
    let g = admin(&["Hi."], 1, 1).await;
    let c = g.first().await;
    for model in ["gone.gguf", "unload_model"] {
        let op = format!("op-pick-{model}");
        let (s, j) = g.update(&op, &c, json!({"model": model})).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
        assert!(j["message"].as_str().unwrap().contains(model), "{j}");
    }
}

#[tokio::test]
async fn a_stale_pick_is_a_conflict_and_a_repeated_one_counts_once() {
    let g = admin(&["Hi."], 1, 1).await;
    let old = g.first().await;
    let (s, first) = g.update("op-pick-0001", &old, json!({"model": BIG})).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    let (s, again) = g.update("op-pick-0001", &old, json!({"model": BIG})).await;
    assert_eq!(s, StatusCode::OK, "{again}");
    assert_eq!(again["rev"], first["rev"]);
    let (s, j) = g
        .update("op-pick-0002", &old, json!({"model": SMALL}))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{j}");
    assert_eq!(g.first().await["load_model"], BIG);
}

#[tokio::test]
async fn the_admin_password_opens_the_list_and_never_comes_back() {
    let g = admin(&["Hi."], 1, 1).await;
    g.fake.set_admin_password("s3cret-admin");
    let c = g.first().await;
    let op = json!({"op_id": "op-again-0001"});
    let path = format!("/api/connections/{}/refresh", c["id"]);
    let (_, _, c) = send(&g.h.app, post_local(&path, op)).await;
    assert_eq!(c["caps"]["admin"], "locked", "{c}");
    assert_eq!(c["has_admin_password"], false);

    let (s, j) = g
        .update("op-pass-0001", &c, json!({"admin_password": "wrong-one"}))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{j}");
    let (s, c) = g
        .update(
            "op-pass-0002",
            &c,
            json!({"admin_password": "s3cret-admin"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["caps"]["admin"], "on");
    assert_eq!(c["has_admin_password"], true);

    g.pick("op-pick-0003", BIG).await;
    let id = g.new_reply("op-gen-pass1").await;
    assert_eq!(g.finished(id).await["status"], "done");
    let (_, _, sent) = send(
        &g.h.app,
        get(&format!("/api/generations/{id}/request"), None),
    )
    .await;
    let events = g.h.store.read(|c| {
        let all: String = c.query_row("SELECT group_concat(payload, '') FROM events", [], |r| {
            r.get(0)
        })?;
        Ok(all)
    });
    let seen = format!("{:?}{sent}{}", g.connections().await, events.await.unwrap());
    assert!(!seen.contains("s3cret-admin"));
    let sent = g.fake.authorized();
    assert!(sent.iter().any(|(_, h)| h == "Bearer s3cret-admin"));
    assert!(
        sent.iter().all(|(path, _)| path.starts_with("/api/admin/")),
        "{sent:?}"
    );
}

#[tokio::test]
async fn without_a_pick_the_loaded_model_answers() {
    let g = admin(&["Hi."], 1, 1).await;
    let id = g.new_reply("op-gen-none1").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.log(), ["reply Small-7B", "end Small-7B"]);
}

#[tokio::test]
async fn a_reply_loads_its_model_first_and_the_prompt_fits_it() {
    let g = admin(&["Hi."], 1, 1).await;
    g.pick("op-pick-0004", BIG).await;
    g.fake.set_load(FakeLoad::Works, Duration::from_millis(400));
    let id = g.new_reply("op-gen-load1").await;
    let waits = g.loading(id).await;
    assert_eq!(waits["progress"]["loading"], BIG, "{waits}");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hi.");
    assert_eq!(done["progress"], Value::Null);
    assert_eq!(g.fake.log(), ["load big.gguf", "reply big", "end big"]);
    assert_eq!(g.fake.requests()[0]["max_context_length"], 16384);
    let c = g.first().await;
    assert_eq!(c["caps"]["model"], "big");
    assert_eq!(c["caps"]["context_length"], 16384);

    // It is loaded now.
    let id = g.new_reply("op-gen-load2").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.loads(), [BIG]);
}

#[tokio::test]
async fn a_connection_without_a_pick_follows_what_another_one_loaded() {
    let g = admin(&["Hi."], 1, 1).await;
    let big = g.add("op-conn-big01", "Big", BIG).await;
    let job = g.text(big, false).await;
    assert_eq!(g.finished(job).await["status"], "done");
    let id = g.new_reply("op-gen-foll1").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.loads(), [BIG], "it uses whatever is loaded");
    assert_eq!(g.fake.requests()[1]["max_context_length"], 16384);
}

#[tokio::test]
async fn stop_works_while_a_model_loads() {
    let g = admin(&["Hi."], 1, 1).await;
    g.pick("op-pick-0005", BIG).await;
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    let id = g.new_reply("op-gen-stop1").await;
    g.hangs_in_load(id).await;
    let path = format!("/api/generations/{id}/cancel");
    let (s, _, j) = send(
        &g.h.app,
        post_local(&path, json!({"op_id": "op-stop-0001"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.finished(id).await["status"], "cancelled");

    // The next one waits for the load that is under way, and uses it.
    let id = g.new_reply("op-gen-stop2").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(g.job(id).await["status"], "queued");
    g.fake.come_back();
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.log(), ["load big.gguf", "reply big", "end big"]);
}

#[tokio::test]
async fn a_failed_load_is_an_error_and_no_other_model_answers() {
    for (load, says) in [
        (FakeLoad::Fails, "Small-7B"),
        (FakeLoad::Refused, "refused"),
        (FakeLoad::Hangs, "did not come back"),
        (FakeLoad::Ignored, "did not"),
    ] {
        let g = admin(&["Hi."], 1, 1).await;
        g.h.state.engine.set_load_limit(Duration::from_millis(700));
        g.pick("op-pick-0006", BIG).await;
        g.fake.set_load(load, Duration::from_millis(50));
        let id = g.new_reply("op-gen-fail1").await;
        let error = g.error_of(id).await;
        assert!(error.contains(BIG) && error.contains(says), "{error}");
        assert!(g.fake.requests().is_empty(), "{load:?}");
    }
}

/// The name of a `.kcpps` file does not say which model it loads, but the
/// model KoboldCpp was started with is known.
#[tokio::test]
async fn coming_back_with_the_first_model_is_not_a_loaded_config() {
    let mut all = files().to_vec();
    all.push(FakeFile::new("other.kcpps", "Other-13B", 8192));
    let fake = FakeKobold::start_admin(&["Hi."], Duration::from_millis(1), &all, 1).await;
    let url = fake.url();
    let g = setup_at(fake, &url, json!({})).await;
    g.pick("op-pick-0007", "other.kcpps").await;
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(50));
    let id = g.new_reply("op-gen-fail2").await;
    let error = g.error_of(id).await;
    assert!(error.contains("other.kcpps"), "{error}");
    assert!(g.fake.requests().is_empty());

    g.fake.set_load(FakeLoad::Works, Duration::from_millis(50));
    let id = g.new_reply("op-gen-fail3").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.first().await["caps"]["model"], "Other-13B");

    // The config of the first model cannot be told from a failed load.
    g.pick("op-pick-0012", SMALL).await;
    let id = g.new_reply("op-gen-fail4").await;
    let error = g.error_of(id).await;
    assert!(
        error.contains("The model KoboldCpp started with"),
        "{error}"
    );
}

#[tokio::test]
async fn a_model_changed_outside_is_noticed_before_the_next_reply() {
    let g = admin(&["Hi."], 1, 1).await;
    g.pick("op-pick-0008", BIG).await;
    let id = g.new_reply("op-gen-out01").await;
    assert_eq!(g.finished(id).await["status"], "done");
    g.fake.load_outside(&files()[0]);
    let id = g.new_reply("op-gen-out02").await;
    assert_eq!(g.finished(id).await["status"], "done");
    let want = ["load big.gguf", "reply big", "end big"];
    assert_eq!(g.fake.log(), [want, want].concat());
}

#[tokio::test]
async fn a_restart_during_a_load_leaves_no_job_stuck() {
    let g = admin(&["Hi."], 1, 1).await;
    g.pick("op-pick-0009", BIG).await;
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    let id = g.new_reply("op-gen-crash").await;
    g.hangs_in_load(id).await;

    // A second server on what a crash leaves on disk.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(rt_store::DB_FILE);
    let from = g.h._dir.path().join(rt_store::DB_FILE);
    let live = rt_store::rusqlite::Connection::open(from).unwrap();
    live.execute("VACUUM INTO ?1", [file.to_str().unwrap()])
        .unwrap();
    let store = Store::open(dir.path()).unwrap();
    crate::engine::spawn(&AppState::new(store.clone(), AuthMode::Local));
    let me = g.me;
    let job = || async { store.read(move |c| gens::get(c, me, id)).await.unwrap() };

    // KoboldCpp still loads, which is no reason to give up on the reply.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let now = job().await;
    assert_eq!(now.status, "queued", "{:?}", now.error);
    g.fake.set_load(FakeLoad::Works, Duration::from_millis(20));
    g.fake.come_back();
    for _ in 0..1000 {
        if job().await.status != "queued" && job().await.status != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let now = job().await;
    assert_eq!(now.status, "done", "{:?}", now.error);
    assert_eq!(now.output, "Hi.");
    assert_eq!(g.fake.loads(), [BIG], "it came back with the right one");
}

/// No `load` in the log before the reply that ran has ended.
fn assert_no_load_during_a_reply(log: &[String]) {
    let mut writing = 0;
    for l in log {
        match l.split(' ').next().unwrap() {
            "reply" => writing += 1,
            "end" => writing -= 1,
            _ => assert_eq!(writing, 0, "{log:?}"),
        }
    }
}

#[tokio::test]
async fn connections_and_users_on_one_address_take_turns() {
    // It says that it runs four requests at once.
    let g = admin(&["a"; 10], 20, 4).await;
    let small = g.add("op-conn-small", "Small", FIRST).await;
    let big = g.add("op-conn-big02", "Big", BIG).await;
    let approve = json!({"op_id": "op-approve-all", "url": g.fake.url(), "all_users": true});
    send(&g.h.app, post_local("/api/endpoints/approve", approve)).await;
    add_user(&g.h.store, "bob", "bobs-password").await;
    let url = g.first().await["base_url"].as_str().unwrap().to_string();
    let (bob, theirs) =
        g.h.store
            .write(Durability::Full, move |tx| {
                let bob = tx.query_row("SELECT id FROM users WHERE handle = 'bob'", [], |r| {
                    r.get::<_, i64>(0)
                })?;
                let new = rt_store::connections::NewConnection {
                    name: "Bob's",
                    kind: "koboldcpp",
                    base_url: &url,
                    caps: &json!({"parallel": 4, "models": [SMALL, BIG, FIRST], "admin": "on"}),
                };
                let c = rt_store::connections::create(tx, bob, &new)?.id;
                tx.execute(
                    "UPDATE connections SET load_model = ?2 WHERE id = ?1",
                    (c, BIG),
                )?;
                Ok((bob, c))
            })
            .await
            .unwrap();
    let mine = [
        g.text(small, false).await,
        g.text(big, false).await,
        g.text(small, false).await,
    ];
    let bobs = g.text_for(bob, theirs, false).await;
    for id in mine {
        assert_eq!(g.finished(id).await["status"], "done");
    }
    for _ in 0..500 {
        let j = g.h.store.read(move |c| gens::get(c, bob, bobs)).await;
        let j = j.unwrap();
        if j.status == "done" {
            break;
        }
        assert_ne!(j.status, "error", "{:?}", j.error);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let log = g.fake.log();
    assert_no_load_during_a_reply(&log);
    let replies: Vec<&String> = log.iter().filter(|l| l.starts_with("reply")).collect();
    assert_eq!(
        replies,
        ["reply Small-7B", "reply big", "reply Small-7B", "reply big"]
    );
}

#[tokio::test]
async fn jobs_for_the_loaded_model_run_together_up_to_the_limit() {
    let g = admin(&["a"; 20], 30, 2).await;
    let big = g.add("op-conn-big03", "Big", BIG).await;
    let other = g.add("op-conn-big04", "Big too", BIG).await;
    let ids = [
        g.text(big, false).await,
        g.text(other, false).await,
        g.text(big, false).await,
    ];
    for id in ids {
        assert_eq!(g.finished(id).await["status"], "done");
    }
    let log = g.fake.log();
    assert_eq!(log[..3], ["load big.gguf", "reply big", "reply big"]);
    assert_eq!(log[3], "end big", "a third one waits: {log:?}");
    assert_eq!(g.fake.loads(), [BIG]);
}

#[tokio::test]
async fn background_work_for_another_model_waits_for_every_reply() {
    let g = admin(&["a"; 10], 20, 4).await;
    let small = g.add("op-conn-smal2", "Small", FIRST).await;
    let big = g.add("op-conn-big05", "Big", BIG).await;
    let first = g.text(small, false).await;
    g.wait(first, |j| j["status"] == "running").await;
    let background = g.text(big, true).await;
    let mut replies = vec![first];
    for _ in 0..3 {
        replies.push(g.text(small, false).await);
    }
    for id in replies {
        assert_eq!(g.finished(id).await["status"], "done");
    }
    assert_eq!(g.finished(background).await["status"], "done");
    assert_eq!(g.fake.loads(), [FIRST, BIG]);
    assert_no_load_during_a_reply(&g.fake.log());
}

#[tokio::test]
async fn a_reply_interrupts_background_work_for_another_model() {
    let words = ["a"; 200];
    let g = admin(&words, 20, 4).await;
    let small = g.add("op-conn-smal3", "Small", FIRST).await;
    let big = g.add("op-conn-big06", "Big", BIG).await;
    let background = g.text(big, true).await;
    g.wait(background, |j| j["status"] == "running").await;
    let asked = g.text(small, false).await;
    g.wait(asked, |j| j["status"] == "running").await;
    assert_eq!(g.job(background).await["status"], "queued");
    assert_eq!(g.fake.loads(), [BIG, FIRST]);
}

#[tokio::test]
async fn a_queued_job_keeps_the_model_it_was_queued_with() {
    let g = admin(&["a"; 20], 20, 1).await;
    let busy = g.add("op-conn-smal4", "Tiny", FIRST).await;
    g.pick("op-pick-0010", BIG).await;
    let first = g.text(busy, false).await;
    g.wait(first, |j| j["status"] == "running").await;
    let id = g.new_reply("op-gen-kept1").await;
    g.pick("op-pick-0011", FIRST).await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.loads(), [FIRST, BIG]);
}

/// The start model, a big one, and two configs.
async fn configs() -> (Gen, [FakeFile; 4]) {
    let all = [
        FakeFile::new(SMALL, "Small-7B", 4096),
        FakeFile::new(BIG, "big", 16384),
        FakeFile::new("other.kcpps", "Other-13B", 8192),
        FakeFile::new("third.kcpps", "Third-3B", 2048),
    ];
    let fake = FakeKobold::start_admin(&["Hi."], Duration::from_millis(1), &all, 1).await;
    let url = fake.url();
    (setup_at(fake, &url, json!({})).await, all)
}

#[tokio::test]
async fn a_failed_config_is_an_error_also_after_a_switch_outside() {
    let (g, all) = configs().await;
    let id = g.new_reply("op-gen-cfg01").await;
    g.finished(id).await;
    g.fake.load_outside(&all[3]);
    let id = g.new_reply("op-gen-cfg02").await;
    g.finished(id).await;
    let c = g.connections().await.remove(0);
    let pick = json!({"model": "other.kcpps"});
    let (s, j) = g.update("op-pick-cfg1", &c, pick).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(50));
    for op in ["op-gen-cfg03", "op-gen-cfg04"] {
        let id = g.new_reply(op).await;
        let error = g.error_of(id).await;
        assert!(error.contains("other.kcpps"), "{error}");
    }
    assert_eq!(g.fake.requests().len(), 2, "{:?}", g.fake.log());
}

#[tokio::test]
async fn a_config_that_was_loaded_outside_can_be_picked() {
    let (g, all) = configs().await;
    g.fake.load_outside(&all[2]);
    g.pick("op-pick-cfg2", "other.kcpps").await;
    for op in ["op-gen-cfg05", "op-gen-cfg06"] {
        let id = g.new_reply(op).await;
        let done = g.finished(id).await;
        assert_eq!(done["status"], "done", "{done}");
    }
    let want = ["reply Other-13B", "end Other-13B"];
    let log = g.fake.log();
    assert_eq!(log[log.len() - 4..], [want, want].concat(), "{log:?}");
}

#[tokio::test]
async fn a_new_address_during_a_load_moves_the_reply_to_its_queue() {
    let (g, all) = configs().await;
    let b = FakeKobold::start_admin(&["B."], Duration::from_millis(1), &all[3..], 1).await;
    let approve = json!({"op_id": "op-approve-two", "url": b.url(), "all_users": true});
    send(&g.h.app, post_local("/api/endpoints/approve", approve)).await;
    g.pick("op-pick-cfg3", BIG).await;
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    let id = g.new_reply("op-gen-cfg07").await;
    g.hangs_in_load(id).await;
    let c = g.first().await;
    let (s, j) = g.update("op-move-0001", &c, json!({"url": b.url()})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.fake.come_back();
    // It was queued for a model that the new server does not have.
    let error = g.error_of(id).await;
    assert!(error.contains(BIG) && error.contains(&b.url()), "{error}");
    assert!(g.fake.requests().is_empty() && b.requests().is_empty());
}

#[tokio::test]
async fn a_load_over_the_limit_is_used_once_it_is_done() {
    let g = admin(&["Hi."], 1, 1).await;
    g.h.state.engine.set_load_limit(Duration::from_millis(300));
    g.pick("op-pick-cfg4", BIG).await;
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    let id = g.new_reply("op-gen-cfg08").await;
    assert!(g.error_of(id).await.contains("did not come back"));
    g.fake.come_back();
    let id = g.new_reply("op-gen-cfg09").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.loads(), [BIG]);
}

#[tokio::test]
async fn a_picked_file_that_is_loaded_already_is_not_loaded_again() {
    let g = admin(&["Hi."], 1, 1).await;
    g.fake.load_outside(&files()[1]);
    g.pick("op-pick-cfg5", BIG).await;
    let id = g.new_reply("op-gen-cfg10").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert!(g.fake.loads().is_empty());
}

#[tokio::test]
async fn background_work_that_makes_room_says_no_longer_that_it_loads() {
    let g = admin(&["a"; 10], 5, 1).await;
    let small = g.add("op-conn-cfg1", "Tiny", FIRST).await;
    let big = g.add("op-conn-cfg2", "Zbig", BIG).await;
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    let background = g.text(big, true).await;
    g.hangs_in_load(background).await;
    let asked = g.text(small, false).await;
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    g.fake.come_back();
    g.loading(asked).await;
    let last = g.h.store.read(move |c| {
        let last: String = c.query_row(
            "SELECT payload FROM events WHERE json_extract(payload, '$.generation.id') = ?1
             ORDER BY rowid DESC LIMIT 1",
            [background],
            |r| r.get(0),
        )?;
        Ok(last)
    });
    let last: Value = serde_json::from_str(&last.await.unwrap()).unwrap();
    assert_eq!(last["generation"]["progress"], Value::Null, "{last}");
    g.fake.set_load(FakeLoad::Works, Duration::from_millis(20));
    g.fake.come_back();
    assert_eq!(g.finished(background).await["status"], "done");
}

const OTHER: &str = "other.kcpps";

impl Gen {
    /// A reply whose load goes over the limit.
    async fn late(&self, op: &str) {
        let id = self.new_reply(op).await;
        let error = self.error_of(id).await;
        assert!(error.contains("did not come back"), "{error}");
    }

    async fn answered(&self, op: &str) {
        let id = self.new_reply(op).await;
        let done = self.finished(id).await;
        assert_eq!(done["status"], "done", "{done} {:?}", self.fake.log());
    }

    /// `OTHER` loaded this model before somebody edited it.
    async fn other_was(&self, model: &str, context: u32) {
        let url = self.first().await["base_url"].as_str().unwrap().to_string();
        let old = json!({"model": model, "context_length": context});
        let write = move |tx: &rt_store::rusqlite::Transaction<'_>| {
            rt_store::model_loads::done(tx, &url, OTHER, &old)?;
            rt_store::model_loads::forget(tx, &url)
        };
        self.h.store.write(Durability::Full, write).await.unwrap();
    }

    /// Waits until KoboldCpp was asked for this many loads.
    async fn asked_for(&self, loads: usize) {
        for _ in 0..1000 {
            if self.fake.loads().len() == loads {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("not {loads} loads: {:?}", self.fake.log());
    }

    /// How many loads and models that files loaded are stored.
    async fn noted(&self) -> i64 {
        let count = "SELECT (SELECT count(*) FROM model_loads)
            + (SELECT count(*) FROM loaded_models)";
        let read = self
            .h
            .store
            .read(|c| Ok(c.query_row(count, [], |r| r.get(0))?));
        read.await.unwrap()
    }

    /// The last load was asked for an hour ago.
    async fn an_hour_later(&self) {
        let write = |tx: &rt_store::rusqlite::Transaction<'_>| {
            Ok(tx.execute("UPDATE model_loads SET asked_at = asked_at - 3600", [])?)
        };
        let changed = self.h.store.write(Durability::Full, write).await.unwrap();
        assert_eq!(changed, 1);
    }

    /// The start model loads in time for `OTHER`, which then goes over the
    /// limit.
    async fn other_is_late(&self, op: &str) {
        self.h
            .state
            .engine
            .set_load_limit(Duration::from_millis(600));
        self.fake
            .set_load(FakeLoad::Works, Duration::from_millis(50));
        let id = self.new_reply(op).await;
        while self.fake.loads().is_empty() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        self.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
        let error = self.error_of(id).await;
        assert!(error.contains("did not come back"), "{error}");
        assert_eq!(self.fake.loads(), [FIRST, OTHER]);
    }
}

#[tokio::test]
async fn a_config_over_the_limit_is_used_once_it_is_done() {
    let (g, _) = configs().await;
    g.pick("op-pick-slow1", OTHER).await;
    g.other_is_late("op-gen-slow01").await;
    g.fake.come_back();
    g.answered("op-gen-slow02").await;
    assert_eq!(g.fake.loads(), [FIRST, OTHER], "not loaded again");
    assert_eq!(g.fake.log().last().unwrap(), "end Other-13B");
    g.answered("op-gen-slow03").await;
    assert_eq!(g.fake.loads(), [FIRST, OTHER]);
}

#[tokio::test]
async fn a_start_model_over_the_limit_is_not_loaded_again_for_a_config() {
    let (g, all) = configs().await;
    g.fake.load_outside(&all[1]);
    g.pick("op-pick-slow2", OTHER).await;
    (g.h.state.engine).set_load_limit(Duration::from_millis(300));
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    g.late("op-gen-slow04").await;
    g.fake.come_back();
    g.late("op-gen-slow05").await;
    g.fake.come_back();
    g.answered("op-gen-slow06").await;
    assert_eq!(g.fake.loads(), [FIRST, OTHER]);
    assert_eq!(g.fake.log().last().unwrap(), "end Other-13B");
}

#[tokio::test]
async fn a_changed_config_over_the_limit_is_used_in_the_end() {
    let (g, _) = configs().await;
    g.pick("op-pick-slow3", OTHER).await;
    g.other_was("Old-3B", 2048).await;
    (g.h.state.engine).set_load_limit(Duration::from_millis(300));
    g.fake.set_load(FakeLoad::Hangs, Duration::ZERO);
    for op in ["op-gen-slow07", "op-gen-slow08", "op-gen-slow09"] {
        g.late(op).await;
        g.fake.come_back();
    }
    g.answered("op-gen-slow10").await;
    assert_eq!(g.fake.loads(), [OTHER, FIRST, OTHER]);
}

/// KoboldCpp came back with the start model after the limit.
#[tokio::test]
async fn a_config_that_fails_after_the_limit_is_not_taken_for_loaded() {
    let (g, all) = configs().await;
    g.pick("op-pick-slow4", OTHER).await;
    g.other_is_late("op-gen-slow11").await;
    g.fake.load_outside(&all[0]);
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(100));
    let id = g.new_reply("op-gen-slow12").await;
    let error = g.error_of(id).await;
    assert!(error.contains("came back with \"Small-7B\""), "{error}");
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
}

/// Somebody gave up on the slow config and started KoboldCpp with another one.
#[tokio::test]
async fn a_model_that_was_started_later_is_not_taken_for_the_config() {
    let (g, all) = configs().await;
    g.pick("op-pick-slow5", OTHER).await;
    g.other_is_late("op-gen-slow13").await;
    g.an_hour_later().await;
    g.fake.set_load(FakeLoad::Works, Duration::from_millis(20));
    g.fake.load_outside(&all[3]);
    g.answered("op-gen-slow14").await;
    assert_eq!(g.fake.loads(), [FIRST, OTHER, FIRST, OTHER]);
    assert_eq!(g.fake.log().last().unwrap(), "end Other-13B");
}

#[tokio::test]
async fn a_config_needs_a_kobold_that_lists_its_start_model() {
    let (g, _) = configs().await;
    g.fake.without_start_model();
    g.pick("op-pick-slow6", OTHER).await;
    let id = g.new_reply("op-gen-slow15").await;
    let error = g.error_of(id).await;
    for says in [
        OTHER,
        "does not list the model it was started with",
        ".gguf",
    ] {
        assert!(error.contains(says), "{error}");
    }
    assert!(!error.contains("password"), "{error}");
    assert!(g.fake.log().is_empty(), "{:?}", g.fake.log());

    g.pick("op-pick-slow7", BIG).await;
    g.answered("op-gen-slow16").await;
    assert_eq!(g.fake.loads(), [BIG]);
}

#[tokio::test]
async fn one_failed_question_does_not_lose_a_config_that_came_up() {
    let (g, _) = configs().await;
    g.pick("op-pick-slow8", OTHER).await;
    g.other_is_late("op-gen-slow17").await;
    g.fake.come_back();
    g.fake.fail_uptime(1);
    g.answered("op-gen-slow18").await;
    assert_eq!(g.fake.loads(), [FIRST, OTHER], "not loaded again");
}

/// After a restart by hand the start model can be another one.
#[tokio::test]
async fn a_start_model_from_before_a_restart_is_loaded_again_for_a_config() {
    let (g, all) = configs().await;
    g.pick("op-pick-slow9", BIG).await;
    g.answered("op-gen-slow19").await;
    g.pick("op-pick-slow10", FIRST).await;
    g.answered("op-gen-slow20").await;
    g.an_hour_later().await;
    g.fake.load_outside(&all[0]);
    g.pick("op-pick-slow11", OTHER).await;
    g.answered("op-gen-slow21").await;
    assert_eq!(g.fake.loads(), [BIG, FIRST, FIRST, OTHER]);
}

/// Somebody starts KoboldCpp with another model while a reply still waits.
#[tokio::test]
async fn a_model_started_by_hand_during_a_load_is_not_taken_for_the_config() {
    let (g, all) = configs().await;
    g.pick("op-pick-hand1", OTHER).await;
    g.fake.set_load(FakeLoad::Works, Duration::from_millis(100));
    g.fake.next_loads(&[FakeLoad::Works, FakeLoad::Hangs]);
    let id = g.new_reply("op-gen-hand01").await;
    g.asked_for(2).await;
    g.an_hour_later().await;
    g.fake.load_outside(&all[3]);
    let error = g.error_of(id).await;
    assert!(
        error.contains("started again") && error.contains("\"Third-3B\""),
        "{error}"
    );
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());

    // Nor is it what the config loads from now on.
    g.answered("op-gen-hand02").await;
    assert_eq!(g.fake.loads(), [FIRST, OTHER, FIRST, OTHER]);
    assert_eq!(g.fake.log().last().unwrap(), "end Other-13B");
}

/// The same while the start model loads, which the config is compared with.
#[tokio::test]
async fn a_model_started_by_hand_is_not_taken_for_the_start_model() {
    let (g, all) = configs().await;
    g.pick("op-pick-hand2", OTHER).await;
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(100));
    g.fake.next_loads(&[FakeLoad::Hangs]);
    let id = g.new_reply("op-gen-hand03").await;
    g.asked_for(1).await;
    g.an_hour_later().await;
    g.fake.load_outside(&all[3]);
    let error = g.error_of(id).await;
    for says in [OTHER, "started again", "\"Third-3B\""] {
        assert!(error.contains(says), "{error}");
    }
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
    assert_eq!(g.noted().await, 0, "nothing is stored");

    // The next reply compares with the real one.
    g.fake.set_load(FakeLoad::Works, Duration::from_millis(100));
    g.answered("op-gen-hand04").await;
    assert_eq!(g.fake.loads(), [FIRST, FIRST, OTHER]);
    assert_eq!(g.fake.log().last().unwrap(), "end Other-13B");
}

#[tokio::test]
async fn a_model_started_by_hand_is_not_the_start_model_for_an_edited_config() {
    let (g, all) = configs().await;
    g.pick("op-pick-hand3", OTHER).await;
    g.other_was("Old-3B", 2048).await;
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(100));
    g.fake.next_loads(&[FakeLoad::Works, FakeLoad::Hangs]);
    let id = g.new_reply("op-gen-hand05").await;
    g.asked_for(2).await;
    g.an_hour_later().await;
    g.fake.load_outside(&all[3]);
    let error = g.error_of(id).await;
    assert!(error.contains("started again"), "{error}");
    assert_eq!(g.fake.loads(), [OTHER, FIRST]);
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
    assert_eq!(g.noted().await, 0, "nothing is stored");
}

#[tokio::test]
async fn an_edited_config_that_fails_is_not_the_start_model_it_used_to_load() {
    let (g, _) = configs().await;
    g.pick("op-pick-edit1", OTHER).await;
    g.other_was("Small-7B", 4096).await;
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(100));
    g.fake.next_loads(&[FakeLoad::Works, FakeLoad::Works]);
    for op in ["op-gen-edit01", "op-gen-edit02"] {
        let id = g.new_reply(op).await;
        let error = g.error_of(id).await;
        assert!(error.contains("came back with \"Small-7B\""), "{error}");
    }
    assert_eq!(g.fake.loads()[..3], [OTHER, FIRST, OTHER]);
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
}

#[tokio::test]
async fn an_edited_config_that_fails_after_the_limit_is_not_the_start_model() {
    let (g, all) = configs().await;
    g.pick("op-pick-edit2", OTHER).await;
    g.other_was("Small-7B", 4096).await;
    (g.h.state.engine).set_load_limit(Duration::from_millis(600));
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(100));
    let loads = [FakeLoad::Works, FakeLoad::Works, FakeLoad::Hangs];
    g.fake.next_loads(&loads);
    g.late("op-gen-edit03").await;
    g.fake.load_outside(&all[0]);
    let id = g.new_reply("op-gen-edit04").await;
    let error = g.error_of(id).await;
    assert!(error.contains("came back with \"Small-7B\""), "{error}");
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
}

/// Then nothing tells who started the program, and the start model decides.
#[tokio::test]
async fn a_config_loads_on_a_kobold_that_gives_no_uptime() {
    let (g, _) = configs().await;
    g.fake.fail_uptime(usize::MAX);
    g.pick("op-pick-noup1", OTHER).await;
    g.fake.set_load(FakeLoad::Works, Duration::from_millis(100));
    g.fake.next_loads(&[FakeLoad::Works, FakeLoad::Fails]);
    let id = g.new_reply("op-gen-noup1").await;
    let error = g.error_of(id).await;
    assert!(error.contains("came back with \"Small-7B\""), "{error}");
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
    g.answered("op-gen-noup2").await;
    assert_eq!(g.fake.log().last().unwrap(), "end Other-13B");
}

/// The first load shows that the config changed, and that stays known when the
/// job ends before the config is loaded again.
#[tokio::test]
async fn an_edited_config_is_not_the_start_model_when_that_loads_too_slowly() {
    let (g, all) = configs().await;
    g.pick("op-pick-edit3", OTHER).await;
    g.other_was("Small-7B", 4096).await;
    (g.h.state.engine).set_load_limit(Duration::from_millis(600));
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(100));
    g.fake.next_loads(&[FakeLoad::Works, FakeLoad::Hangs]);
    g.late("op-gen-edit05").await;
    g.fake.load_outside(&all[0]);
    let id = g.new_reply("op-gen-edit06").await;
    let error = g.error_of(id).await;
    assert!(error.contains("came back with \"Small-7B\""), "{error}");
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
}

#[tokio::test]
async fn an_edited_config_is_not_the_start_model_after_a_stop() {
    let (g, _) = configs().await;
    g.pick("op-pick-edit4", OTHER).await;
    g.other_was("Small-7B", 4096).await;
    g.fake.set_load(FakeLoad::Fails, Duration::from_millis(100));
    g.fake.next_loads(&[FakeLoad::Works, FakeLoad::Works]);
    let id = g.new_reply("op-gen-edit07").await;
    g.asked_for(2).await;
    let path = format!("/api/generations/{id}/cancel");
    let stop = json!({"op_id": "op-stop-edit1"});
    let (s, _, j) = send(&g.h.app, post_local(&path, stop)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.finished(id).await["status"], "cancelled");
    let id = g.new_reply("op-gen-edit08").await;
    let error = g.error_of(id).await;
    assert!(error.contains("came back with \"Small-7B\""), "{error}");
    assert!(g.fake.requests().is_empty(), "{:?}", g.fake.log());
}
