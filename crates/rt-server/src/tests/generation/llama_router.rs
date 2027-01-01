// SPDX-License-Identifier: AGPL-3.0-or-later

//! A `llama-server` started without a model (#1198): a connection picks one
//! of its models, and a reply waits while llama.cpp loads it.

use rt_gen::fake_router::{FakeModel, FakeRouter};

use super::*;

const SMALL: &str = "org/small-GGUF:Q4_K_M";
const BIG: &str = "big";

fn models() -> [FakeModel; 2] {
    let mut big = FakeModel::new(BIG, 16384, 1);
    big.vision = true;
    [FakeModel::new(SMALL, 4096, 2), big]
}

/// A chat on a router that has nothing loaded, with a connection for `model`.
async fn router_with(tokens: &[&str], delay_ms: u64, model: &str) -> Gen<FakeRouter> {
    let fake = FakeRouter::start(tokens, Duration::from_millis(delay_ms), &models()).await;
    let url = fake.url();
    setup_at(fake, &url, json!({"name": "Main", "model": model})).await
}

impl Gen<FakeRouter> {
    async fn named(&self, name: &str) -> Value {
        let all = self.connections().await;
        all.into_iter().find(|c| c["name"] == name).unwrap()
    }

    async fn add_model(&self, op: &str, name: &str, model: &str) -> i64 {
        let body = json!({"op_id": op, "url": self.fake.url(), "name": name, "model": model});
        let (s, _, j) = send(&self.h.app, post_local("/api/connections", body)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        assert_eq!(j["caps"]["model"], model, "{j}");
        j["id"].as_i64().unwrap()
    }

    async fn check_again(&self, op: &str, c: &Value) -> (StatusCode, Value) {
        let path = format!("/api/connections/{}/refresh", c["id"]);
        let (s, _, j) = send(&self.h.app, post_local(&path, json!({"op_id": op}))).await;
        (s, j)
    }

    /// Waits until as many replies were asked for since `before` in the log.
    async fn replies(&self, before: usize, count: usize) {
        for _ in 0..4000 {
            let log = self.fake.log();
            let asked = log[before..].iter().filter(|l| l.starts_with("reply "));
            if asked.count() >= count {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no {count} replies in {:?}", &self.fake.log()[before..]);
    }

    /// Waits until the log has this line.
    async fn until(&self, line: &str) {
        for _ in 0..1000 {
            if self.fake.log().iter().any(|l| l == line) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no {line:?} in {:?}", self.fake.log());
    }
}

#[tokio::test]
async fn checking_a_router_lists_its_models_and_loads_none() {
    let g = router_with(&["Hi."], 1, BIG).await;
    let body = json!({"url": g.fake.url()});
    let (s, _, j) = send(&g.h.app, post_local("/api/connections/probe", body)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["caps"]["kind"], "llamacpp");
    assert_eq!(j["caps"]["models"], json!([SMALL, BIG]), "{j}");
    assert_eq!(j["caps"]["model"], SMALL, "the first one: {j}");
    // What the list says about a model that is not loaded. The size there is
    // the one it was trained with, not the one it will have.
    let c = g.named("Main").await;
    assert_eq!(c["caps"]["model"], BIG, "{c}");
    assert_eq!(c["caps"]["context_length"], Value::Null, "{c}");
    assert_eq!(c["caps"]["vision"], true);
    let (s, j) = g.check_again("op-again-r001", &c).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert!(g.fake.loads().is_empty(), "{:?}", g.fake.log());
}

#[tokio::test]
async fn a_new_connection_starts_with_the_model_that_is_loaded() {
    let g = router_with(&["Hi."], 1, SMALL).await;
    g.fake.load_outside(BIG);
    let body = json!({"url": g.fake.url()});
    let (_, _, j) = send(&g.h.app, post_local("/api/connections/probe", body)).await;
    assert_eq!(j["caps"]["model"], BIG, "{j}");
    g.fake.load_outside(SMALL);
    let c = g.named("Main").await;
    let (_, c) = g.check_again("op-again-r002", &c).await;
    assert_eq!(c["caps"]["model"], SMALL, "the pick stays: {c}");
    assert_eq!(c["caps"]["parallel"], 2, "{c}");
}

#[tokio::test]
async fn only_a_listed_model_can_be_picked_and_a_stale_pick_is_a_conflict() {
    let g = router_with(&["Hi."], 1, SMALL).await;
    let old = g.named("Main").await;
    let (s, j) = g
        .update("op-pick-r001", &old, json!({"model": "gone"}))
        .await;
    assert!(!s.is_success(), "{j}");
    assert!(j["message"].as_str().unwrap().contains("gone"), "{j}");
    let pick = json!({"model": BIG});
    let (s, first) = g.update("op-pick-r002", &old, pick.clone()).await;
    assert_eq!(s, StatusCode::OK, "{first}");
    let (_, again) = g.update("op-pick-r002", &old, pick).await;
    assert_eq!(again["rev"], first["rev"]);
    let (s, _) = g
        .update("op-pick-r003", &old, json!({"model": SMALL}))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(g.named("Main").await["caps"]["model"], BIG);
}

#[tokio::test]
async fn a_reply_says_that_its_model_loads_and_every_request_names_it() {
    let g = router_with(&["Hi", "."], 1, BIG).await;
    g.fake.set_takes(Duration::from_millis(400));
    let (s, att) = g.attach(png_bytes(8, 8)).await;
    assert_eq!(s, StatusCode::OK, "{att}");
    let (s, j) = g
        .say_with("op-say-r001", "What is this?", json!([att["hash"]]))
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = g.new_reply("op-gen-r001").await;
    let waits = g.loading(id).await;
    assert_eq!(waits["progress"]["loading"], BIG, "{waits}");
    assert_eq!(waits["status"], "queued");
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(done["output"], "Hi.");
    assert_eq!(done["progress"], Value::Null);
    assert_eq!(g.fake.log(), ["load big", "reply big", "end big"]);

    let sent = g.fake.requests();
    assert_eq!(sent[0]["model"], BIG);
    let prompt = sent[0]["prompt"]["prompt_string"].as_str().unwrap();
    assert!(prompt.contains("<__media_big__>"), "{prompt}");

    // An exact token count is for that model too.
    let path = format!("/api/chats/{}/prompt", g.chat);
    let body = json!({"kind": "new", "exact": true});
    let (s, _, p) = send(&g.h.app, post_local(&path, body)).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert!(p["exact_tokens"].as_u64().unwrap() > 0, "{p}");
    assert_eq!(g.fake.asked("/tokenize"), [Some(BIG.to_string())]);
}

#[tokio::test]
async fn an_exact_count_does_not_load_a_model() {
    let g = router_with(&["Hi."], 1, BIG).await;
    let path = format!("/api/chats/{}/prompt", g.chat);
    let body = json!({"kind": "new", "exact": true});
    let (s, _, p) = send(&g.h.app, post_local(&path, body)).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["exact_tokens"], Value::Null, "{p}");
    assert!(g.fake.loads().is_empty());
}

#[tokio::test]
async fn context_vision_and_slots_are_those_of_the_picked_model() {
    let g = router_with(&["Hi."], 1, SMALL).await;
    let big = g.add_model("op-conn-r001", "Big", BIG).await;
    let small = g.named("Main").await["id"].as_i64().unwrap();
    for id in [small, big] {
        let job = g.text(id, false).await;
        assert_eq!(g.finished(job).await["status"], "done");
    }
    let facts = |c: Value| {
        let c = &c["caps"];
        json!([c["model"], c["context_length"], c["vision"], c["parallel"]])
    };
    assert_eq!(
        facts(g.named("Main").await),
        json!([SMALL, 4096, false, 2]),
        "what one slot has is not divided again"
    );
    assert_eq!(facts(g.named("Big").await), json!([BIG, 16384, true, 1]));
}

#[tokio::test]
async fn two_models_write_at_the_same_time_and_each_keeps_its_slots() {
    let g = router_with(&["a", "b"], 1, SMALL).await;
    let small = g.named("Main").await["id"].as_i64().unwrap();
    let big = g.add_model("op-conn-r002", "Big", BIG).await;
    let same = g.add_model("op-conn-r003", "Big too", BIG).await;
    // The slots of a model are known once it was loaded.
    for id in [small, big, same] {
        let job = g.text(id, false).await;
        assert_eq!(g.finished(job).await["status"], "done");
    }
    let before = g.fake.log().len();
    g.fake.hold(true);
    let mut jobs = Vec::new();
    for id in [big, same, small, small, small] {
        jobs.push(g.text(id, false).await);
    }
    // All slots are in use, and the other two jobs wait for one.
    g.replies(before, 3).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    g.fake.hold(false);
    for id in jobs {
        assert_eq!(g.finished(id).await["status"], "done");
    }
    let (mut now, mut most) = ([0, 0], [0, 0]);
    let mut together = false;
    for l in &g.fake.log()[before..] {
        let (what, model) = l.split_once(' ').unwrap();
        let of = usize::from(model == BIG);
        match what {
            "reply" => now[of] += 1,
            "end" => now[of] -= 1,
            _ => panic!("nothing has to load: {l}"),
        }
        most[of] = most[of].max(now[of]);
        together |= now[0] > 0 && now[1] > 0;
    }
    assert_eq!(most, [2, 1], "{:?}", g.fake.log());
    assert!(together, "{:?}", g.fake.log());
}

#[tokio::test]
async fn stop_works_while_the_router_loads() {
    let g = router_with(&["Hi."], 1, BIG).await;
    g.fake.set_takes(Duration::from_secs(600));
    let id = g.new_reply("op-gen-r002").await;
    g.loading(id).await;
    let path = format!("/api/generations/{id}/cancel");
    let (s, _, j) = send(
        &g.h.app,
        post_local(&path, json!({"op_id": "op-stop-r001"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.finished(id).await["status"], "cancelled");
    assert!(g.fake.requests().is_empty());
    // The line is free again: another model of the router answers.
    let small = g.add_model("op-conn-r004", "Small", SMALL).await;
    g.fake.set_takes(Duration::from_millis(20));
    let job = g.text(small, false).await;
    assert_eq!(g.finished(job).await["status"], "done");
}

#[tokio::test]
async fn a_model_that_cannot_answer_is_an_error_that_names_it() {
    type Break = fn(&FakeRouter);
    let cases: [(Break, &str); 4] = [
        (|f| f.set_broken(BIG, true), "memory"),
        (|f| f.remove(BIG), "pick another model"),
        (|f| f.no_autoload(), "--no-models-autoload"),
        (
            |f| f.restart_with(Some(FakeModel::new("other", 4096, 1))),
            "Check",
        ),
    ];
    for (break_it, says) in cases {
        let g = router_with(&["Hi."], 1, BIG).await;
        break_it(&g.fake);
        let id = g.new_reply("op-gen-r003").await;
        let error = g.error_of(id).await;
        assert!(error.contains(BIG) && error.contains(says), "{error}");
        assert!(g.fake.requests().is_empty(), "{error}");
    }
}

#[tokio::test]
async fn without_loading_on_request_a_loaded_model_still_answers() {
    let g = router_with(&["Hi."], 1, BIG).await;
    g.fake.no_autoload();
    g.fake.load_outside(BIG);
    let id = g.new_reply("op-gen-r005").await;
    assert_eq!(g.finished(id).await["status"], "done");
}

#[tokio::test]
async fn a_reply_does_not_wait_for_background_work_that_keeps_the_only_place() {
    let g = router_with(&["a", "b", "c", "d"], 1000, BIG).await;
    g.fake.set_max(1);
    let small = g.add_model("op-conn-r005", "Small", SMALL).await;
    let background = g.text(small, true).await;
    g.until(&format!("reply {SMALL}")).await;
    let id = g.new_reply("op-gen-r006").await;
    assert_eq!(g.finished(id).await["status"], "done");
    let now = g.job(background).await;
    assert_ne!(now["status"], "done", "it made room: {:?}", g.fake.log());
    assert_eq!(g.finished(background).await["status"], "done");
}

#[tokio::test]
async fn background_work_that_made_room_waits_until_the_reply_is_over() {
    // Given a router with one place, which background work writes in.
    let g = router_with(&["a", "b", "c", "d"], 300, BIG).await;
    g.fake.set_max(1);
    let small = g.add_model("op-conn-r006", "Small", SMALL).await;
    let background = g.text(small, true).await;
    g.until(&format!("reply {SMALL}")).await;
    // When a reply needs another model.
    let id = g.new_reply("op-gen-r011").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.finished(background).await["status"], "done");
    // Then its model is loaded once, and the other one after it.
    let (load, reply, end) = (
        format!("load {SMALL}"),
        format!("reply {SMALL}"),
        format!("end {SMALL}"),
    );
    let (load, reply, end) = (load.as_str(), reply.as_str(), end.as_str());
    assert_eq!(
        g.fake.log(),
        [
            load,
            reply,
            end,
            "load big",
            "reply big",
            "end big",
            load,
            reply,
            end
        ]
    );
}

#[tokio::test]
async fn background_work_does_not_unload_the_model_of_a_reply_that_is_on_its_way() {
    // Given a router with one place, and a reply that loads its model there.
    let g = router_with(&["a", "b"], 100, BIG).await;
    g.fake.set_max(1);
    g.fake.set_takes(Duration::from_millis(600));
    let small = g.add_model("op-conn-r007", "Small", SMALL).await;
    let id = g.new_reply("op-gen-r012").await;
    g.loading(id).await;
    // When background work needs another model meanwhile.
    let background = g.text(small, true).await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.finished(background).await["status"], "done");
    // Then it loads that after the reply.
    let log = g.fake.log();
    assert_eq!(log[..3], ["load big", "reply big", "end big"], "{log:?}");
    assert_eq!(g.fake.loads(), [BIG, SMALL]);
}

#[tokio::test]
async fn a_reply_that_comes_while_background_work_loads_goes_first() {
    // Given a router with one place, and background work that loads its model
    // there.
    let g = router_with(&["a", "b"], 50, BIG).await;
    g.fake.set_max(1);
    g.fake.set_takes(Duration::from_millis(600));
    let small = g.add_model("op-conn-r012", "Small", SMALL).await;
    let background = g.text(small, true).await;
    g.until(&format!("load {SMALL}")).await;
    // When a reply needs another model.
    let id = g.new_reply("op-gen-r018").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.finished(background).await["status"], "done");
    // Then background work starts again after it.
    assert_eq!(g.fake.loads(), [SMALL, BIG, SMALL]);
    let log = g.fake.log();
    assert_eq!(log[2..4], ["reply big", "end big"], "{log:?}");
}

#[tokio::test]
async fn background_work_goes_on_beside_a_reply_whose_model_is_loaded() {
    let g = router_with(&["a", "b", "c", "d"], 200, BIG).await;
    let small = g.add_model("op-conn-r013", "Small", SMALL).await;
    g.fake.load_outside(BIG);
    g.fake.load_outside(SMALL);
    let background = g.text(small, true).await;
    g.until(&format!("reply {SMALL}")).await;
    let id = g.new_reply("op-gen-r019").await;
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.finished(background).await["status"], "done");
    let log = g.fake.log();
    let begun = log.iter().filter(|l| **l == format!("reply {SMALL}"));
    assert_eq!(begun.count(), 1, "{log:?}");
}

#[tokio::test]
async fn two_replies_with_known_models_load_each_once() {
    // Given a router with one place, and two models that have answered before.
    let g = router_with(&["a", "b"], 50, BIG).await;
    g.fake.set_max(1);
    let small = g.add_model("op-conn-r014", "Small", SMALL).await;
    let big = g.named("Main").await["id"].as_i64().unwrap();
    for id in [small, big] {
        let job = g.text(id, false).await;
        assert_eq!(g.finished(job).await["status"], "done");
    }
    g.fake.set_takes(Duration::from_millis(600));
    let before = g.fake.loads().len();
    // When the second one is asked for while the first one loads.
    let first = g.text(small, false).await;
    while g.fake.loads().len() == before {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let second = g.text(big, false).await;
    for id in [first, second] {
        assert_eq!(g.finished(id).await["status"], "done");
    }
    // Then the router switches once for each.
    assert_eq!(g.fake.loads()[before..], [SMALL, BIG]);
}

#[tokio::test]
async fn a_known_model_shows_that_it_loads_until_it_writes() {
    // Given a model that has answered before and is not loaded any more.
    let g = router_with(&["a", "b", "c", "d"], 200, BIG).await;
    g.fake.set_max(1);
    let small = g.add_model("op-conn-r015", "Small", SMALL).await;
    let id = g.new_reply("op-gen-r020").await;
    assert_eq!(g.finished(id).await["status"], "done");
    let job = g.text(small, false).await;
    assert_eq!(g.finished(job).await["status"], "done");
    g.fake.set_takes(Duration::from_millis(500));
    // When it is needed again.
    let asked = g.fake.asked("/props").len();
    let id = g.new_reply("op-gen-r021").await;
    assert_eq!(g.loading(id).await["progress"]["loading"], BIG);
    let asked = g.fake.asked("/props")[asked..].to_vec();
    assert_eq!(asked, [None], "its details are read later, while it writes");
    // Then it is told until the text comes, and the request loads it.
    let writes = (g.wait(id, |j| !j["output"].as_str().unwrap().is_empty())).await;
    assert_eq!(writes["status"], "running", "{writes}");
    assert_eq!(writes["progress"], Value::Null, "{writes}");
    assert_eq!(g.finished(id).await["output"], "abcd");
}

#[tokio::test]
async fn stop_works_while_a_known_model_loads() {
    let g = router_with(&["Hi."], 1, BIG).await;
    g.fake.set_max(1);
    let small = g.add_model("op-conn-r016", "Small", SMALL).await;
    let id = g.new_reply("op-gen-r022").await;
    assert_eq!(g.finished(id).await["status"], "done");
    let job = g.text(small, false).await;
    assert_eq!(g.finished(job).await["status"], "done");
    g.fake.set_takes(Duration::from_secs(600));
    let id = g.new_reply("op-gen-r023").await;
    g.loading(id).await;
    let stop = post_local(
        &format!("/api/generations/{id}/cancel"),
        json!({"op_id": "op-stop-r002"}),
    );
    let (s, _, j) = send(&g.h.app, stop).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.finished(id).await["status"], "cancelled");
}

#[tokio::test]
async fn a_connection_knows_how_many_models_its_router_holds() {
    let g = router_with(&["Hi."], 1, BIG).await;
    assert_eq!(g.named("Main").await["caps"]["max_loaded"], 4);
    // As with `--models-max 0`.
    g.fake.set_max(0);
    let c = g.named("Main").await;
    let (_, c) = g.check_again("op-again-r005", &c).await;
    assert_eq!(c["caps"]["max_loaded"], Value::Null, "no limit: {c}");
}

#[tokio::test]
async fn waiting_for_another_reply_does_not_count_as_loading() {
    // Given a reply that writes in the only place for longer than a load may
    // take.
    let g = router_with(&["a", "b", "c", "d"], 500, BIG).await;
    g.fake.set_max(1);
    (g.h.state.engine).set_load_limit(Duration::from_millis(1000));
    let small = g.add_model("op-conn-r010", "Small", SMALL).await;
    let first = g.text(small, false).await;
    g.until(&format!("reply {SMALL}")).await;
    // When another reply needs another model, then it waits for its turn.
    let id = g.new_reply("op-gen-r014").await;
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(g.job(first).await["status"], "done");
}

#[tokio::test]
async fn a_check_finds_the_new_models_when_the_picked_one_is_gone() {
    // Given a connection whose model is not there any more.
    let g = router_with(&["Hi."], 1, BIG).await;
    g.fake.remove(BIG);
    // When it is checked again, or its address is saved again.
    let c = g.named("Main").await;
    let (s, j) = g.check_again("op-again-r004", &c).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // Then it has the new list, and the pick stays until the user picks.
    assert_eq!(j["caps"]["models"], json!([SMALL]), "{j}");
    assert_eq!(j["caps"]["model"], BIG, "{j}");
    let same = json!({"url": g.fake.url()});
    let (s, j) = g.update("op-url-r001", &j, same).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(j["caps"]["model"], BIG, "{j}");
    let error = g.error_of(g.new_reply("op-gen-r016").await).await;
    assert!(error.contains("pick another model"), "{error}");
    let (s, j) = g.update("op-pick-r005", &j, json!({"model": SMALL})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let id = g.new_reply("op-gen-r017").await;
    assert_eq!(g.finished(id).await["status"], "done");
}

#[tokio::test]
async fn all_profiles_of_a_model_use_its_slots() {
    // Given a model with two slots, and a profile that has not written yet.
    let g = router_with(&["a", "b"], 1, SMALL).await;
    let small = g.named("Main").await["id"].as_i64().unwrap();
    let other = g.add_model("op-conn-r011", "Other", SMALL).await;
    let job = g.text(small, false).await;
    assert_eq!(g.finished(job).await["status"], "done");
    let before = g.fake.log().len();
    // When it writes beside background work.
    g.fake.hold(true);
    let background = g.text(small, true).await;
    g.replies(before, 1).await;
    let job = g.text(other, false).await;
    g.replies(before, 2).await;
    g.fake.hold(false);
    assert_eq!(g.finished(job).await["status"], "done");
    assert_eq!(g.finished(background).await["status"], "done");
    // Then both go on at the same time.
    let (reply, end) = (format!("reply {SMALL}"), format!("end {SMALL}"));
    assert_eq!(g.fake.log()[before..], [&*reply, &*reply, &*end, &*end]);
}

#[tokio::test]
async fn another_pick_while_a_model_loads_is_followed_and_stays() {
    let g = router_with(&["Hi."], 1, BIG).await;
    g.fake.set_takes(Duration::from_millis(600));
    let id = g.new_reply("op-gen-r007").await;
    g.loading(id).await;
    let c = g.named("Main").await;
    let (s, j) = g.update("op-pick-r004", &c, json!({"model": SMALL})).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(g.finished(id).await["status"], "done");
    assert_eq!(g.fake.requests()[0]["model"], SMALL);
    assert_eq!(g.named("Main").await["caps"]["model"], SMALL);
}

#[tokio::test]
async fn a_server_that_becomes_a_router_says_so_and_a_check_finds_its_models() {
    let fake = FakeRouter::start(&["Hi."], Duration::from_millis(1), &models()).await;
    fake.restart_with(Some(FakeModel::new("solo", 4096, 1)));
    let url = fake.url();
    let g = setup_at(fake, &url, json!({"name": "Main"})).await;
    let id = g.new_reply("op-gen-r008").await;
    assert_eq!(g.finished(id).await["status"], "done");
    let sent = &g.fake.requests()[0];
    assert!(sent.get("model").is_none(), "as before: {sent}");

    g.fake.restart_with(None);
    let id = g.new_reply("op-gen-r009").await;
    let error = g.error_of(id).await;
    assert!(error.contains("Check"), "{error}");
    let c = g.named("Main").await;
    let (s, c) = g.check_again("op-again-r003", &c).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    assert_eq!(c["caps"]["models"], json!([SMALL, BIG]), "{c}");
    let id = g.new_reply("op-gen-r010").await;
    assert_eq!(g.finished(id).await["status"], "done");
}

/// Both models have answered, and there is a place for one. Gives the
/// connections for the small and the big one; the big one is loaded.
async fn both_known(g: &Gen<FakeRouter>) -> [i64; 2] {
    g.fake.set_max(1);
    let small = g.add_model("op-conn-r020", "Small", SMALL).await;
    let big = g.named("Main").await["id"].as_i64().unwrap();
    for id in [small, big] {
        let job = g.text(id, false).await;
        assert_eq!(g.finished(job).await["status"], "done");
    }
    [small, big]
}

#[tokio::test]
async fn the_details_of_a_model_are_read_again_when_a_reply_loaded_it() {
    // Given two known models that take turns, and a llama.cpp that gives one
    // of them less context now.
    let g = router_with(&["Hi", "."], 50, BIG).await;
    let [small, big] = both_known(&g).await;
    g.fake.set_context(SMALL, 2048);
    // When each answers in turn.
    for id in [small, big] {
        let job = g.text(id, false).await;
        assert_eq!(g.finished(job).await["status"], "done");
    }
    // Then the connection has the new size, also after the next reply.
    assert_eq!(g.named("Small").await["caps"]["context_length"], 2048);
    let job = g.text(small, false).await;
    assert_eq!(g.finished(job).await["status"], "done");
    assert_eq!(g.named("Small").await["caps"]["context_length"], 2048);
}

#[tokio::test]
async fn a_check_forgets_what_was_known_about_the_models() {
    let g = router_with(&["Hi", "."], 50, BIG).await;
    let [small, _] = both_known(&g).await;
    g.fake.set_context(SMALL, 2048);
    let c = g.named("Small").await;
    let (s, c) = g.check_again("op-again-r006", &c).await;
    assert_eq!(s, StatusCode::OK, "{c}");
    // The next reply asks before its prompt is built.
    let asked = g.fake.asked("/props").len();
    let job = g.text(small, false).await;
    assert_eq!(g.finished(job).await["status"], "done");
    let asked = g.fake.asked("/props")[asked..].to_vec();
    assert_eq!(asked[..2], [None, Some(SMALL.to_string())]);
}

#[tokio::test]
async fn a_reply_waits_when_its_model_is_just_being_unloaded() {
    // Given a model that llama.cpp unloads for another one. It is still
    // listed as loaded.
    let g = router_with(&["Hi", "."], 50, BIG).await;
    let [small, _] = both_known(&g).await;
    g.fake.set_unloads(Duration::from_millis(1000));
    let first = g.text(small, false).await;
    let asked = g.fake.requests().len();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(g.fake.requests().len(), asked, "it is not gone yet");
    // When a reply needs it.
    let id = g.new_reply("op-gen-r024").await;
    // Then the reply comes after the other one.
    let done = g.finished(id).await;
    assert_eq!(done["status"], "done", "{done}");
    assert_eq!(g.finished(first).await["status"], "done");
}

#[tokio::test]
async fn stop_works_while_the_end_of_a_cut_off_reply_waits() {
    // Given a reply that is cut off, and another model that waits for its
    // place.
    let g = router_with(&["She opened", " the door"], 200, BIG).await;
    let [small, _] = both_known(&g).await;
    let change = json!({"scope": "user", "key": "finish_sentences", "value": true, "base_rev": 0});
    let on = json!({"op_id": "op-set-r001", "changes": [change]});
    let (s, _, j) = send(&g.h.app, post_local("/api/settings", on)).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    g.fake.set_cut(true);
    let before = g.fake.requests().len();
    let id = g.new_reply("op-gen-r025").await;
    while g.fake.requests().len() == before {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    g.fake.set_takes(Duration::from_secs(600));
    g.text(small, false).await;
    // When the user stops it while its last sentence waits for that.
    let waits = (g.wait(id, |j| j["auto_finish"]["finish"] == "running")).await;
    assert_eq!(waits["output"], "She opened the door", "{waits}");
    g.until(&format!("load {SMALL}")).await;
    let stop = post_local(
        &format!("/api/generations/{id}/cancel"),
        json!({"op_id": "op-stop-r003"}),
    );
    let (s, _, j) = send(&g.h.app, stop).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    // Then it ends with the text it has.
    let done = g.finished(id).await;
    assert_eq!(done["status"], "cancelled", "{done}");
    assert_eq!(done["output"], "She opened the door");
    assert_eq!(done["auto_finish"]["finish"], "cancelled");
}
