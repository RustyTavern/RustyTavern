// SPDX-License-Identifier: AGPL-3.0-or-later

//! Card review (LIB-17): the model's findings change nothing until one is
//! accepted, and an accepted one is a new card version.

use rt_store::Durability;
use rt_store::generations as gens;

use super::*;

const AGE: &str = r#"{"kind":"contradiction","problem":"Two ages.","field":"description","find":"She is 30.","replace":"She is 40."}"#;
const SCENARIO: &str = r#"{"kind":"missing","problem":"No scenario.","field":"scenario","find":"","replace":"At the gate."}"#;
const ADVICE: &str = r#"{"kind":"problem","problem":"Who is Tom?","field":"description"}"#;

struct Card {
    g: Gen,
    id: i64,
}

impl Card {
    async fn new(tokens: &[&str], delay_ms: u64) -> Card {
        let g = setup(tokens, delay_ms).await;
        let id = rt_store_character(&g).await;
        let c = Card { g, id };
        let rev = c.view().await["rev"].as_i64().unwrap();
        let (s, j) = c
            .post(
                "update",
                json!({"op_id": "op-card-0001", "base_rev": rev,
                       "fields": {"description": "She is 30. At 40 she joined the guard."}}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{j}");
        c
    }

    async fn view(&self) -> Value {
        let path = format!("/api/characters/{}", self.id);
        send(&self.g.h.app, get(&path, None)).await.2
    }

    async fn rev(&self) -> i64 {
        self.view().await["rev"].as_i64().unwrap()
    }

    async fn post(&self, what: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/characters/{}/{what}", self.id);
        let (s, _, j) = send(&self.g.h.app, post_local(&path, body)).await;
        (s, j)
    }

    async fn review(&self) -> Value {
        let path = format!("/api/characters/{}/review", self.id);
        let (s, _, j) = send(&self.g.h.app, get(&path, None)).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        j["review"].clone()
    }

    async fn start(&self, op: &str, fields: Value) -> (StatusCode, Value) {
        let base_rev = self.rev().await;
        self.post(
            "review",
            json!({"op_id": op, "base_rev": base_rev, "fields": fields}),
        )
        .await
    }

    /// Runs a review to its end and answers with its job id.
    async fn reviewed(&self, op: &str, fields: Value) -> i64 {
        let (s, j) = self.start(op, fields).await;
        assert_eq!(s, StatusCode::OK, "{j}");
        let id = j["id"].as_i64().unwrap();
        assert_eq!(self.g.finished(id).await["status"], "done");
        id
    }

    async fn accept(&self, op: &str, job: i64, index: usize, rev: i64) -> (StatusCode, Value) {
        self.post(
            "review/accept",
            json!({"op_id": op, "base_rev": rev, "generation_id": job, "index": index}),
        )
        .await
    }
}

async fn rt_store_character(g: &Gen) -> i64 {
    let (_, _, j) = send(&g.h.app, get("/api/characters", None)).await;
    j["characters"][0]["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_review_changes_nothing_until_a_suggestion_is_accepted() {
    let answer = format!("Sure!\n[{AGE},\n{SCENARIO},\n{ADVICE}]");
    let c = Card::new(&[&answer], 1).await;
    let before = c.view().await;
    let job = c.reviewed("op-review-001", json!({})).await;

    assert_eq!(c.view().await, before, "reviewing writes nothing");
    let r = c.review().await;
    assert_eq!(r["generation"]["id"], job);
    assert_eq!(r["generation"]["owner"], "core:card-review");
    assert_eq!(r["generation"]["label"], "Seraphina");
    assert_eq!(r["generation"]["character_id"], c.id);
    assert_eq!(r["readable"], true);
    assert_eq!(
        r["missing"],
        json!(["personality", "scenario", "mes_example"])
    );
    let f = r["findings"].as_array().unwrap();
    assert_eq!(f.len(), 3, "{r}");
    assert_eq!(f[0]["kind"], "contradiction");
    assert_eq!(f[1]["kind"], "missing");
    let applies: Vec<_> = f.iter().map(|x| x["applies"].as_bool().unwrap()).collect();
    assert_eq!(applies, [true, true, false]);
    assert!(f.iter().all(|x| x["state"] == "open"));
    let sent = c.g.fake.requests()[0].clone();
    let prompt = sent["prompt"].as_str().unwrap();
    assert!(prompt.contains("At 40 she joined the guard."), "{prompt}");
    assert_eq!(sent["max_length"], 1500);

    // Accepted: one new version, with only that change.
    let rev = before["rev"].as_i64().unwrap();
    let (s, j) = c.accept("op-accept-001", job, 0, rev).await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let after = c.view().await;
    assert_eq!(after["rev"], j["rev"]);
    assert_eq!(
        after["fields"]["description"],
        "She is 40. At 40 she joined the guard."
    );
    let versions = |v: &Value| v["versions"].as_array().unwrap().len();
    assert_eq!(versions(&after), versions(&before) + 1);
    assert_eq!(after["versions"][0]["reason"], "review");
    assert_eq!(c.review().await["findings"][0]["state"], "accepted");

    // A retry is the same change; a second accept is refused.
    let (s, again) = c.accept("op-accept-001", job, 0, rev).await;
    assert_eq!((s, &again), (StatusCode::OK, &j));
    let (s, _) = c.accept("op-accept-002", job, 0, c.rev().await).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(c.view().await, after);

    // Advice has nothing to accept, and dismissing leaves the card alone.
    let (s, _) = c.accept("op-accept-003", job, 2, c.rev().await).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, j) = c
        .post(
            "review/dismiss",
            json!({"op_id": "op-dismiss-01", "generation_id": job, "index": 2}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    assert_eq!(c.review().await["findings"][2]["state"], "dismissed");
    assert_eq!(c.view().await, after);

    // Done with it.
    let path = format!("/api/generations/{job}/used");
    let (s, _, _) = send(
        &c.g.h.app,
        post_local(&path, json!({"op_id": "op-used-0001"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(c.review().await.is_null());
}

#[tokio::test]
async fn a_stale_accept_or_a_changed_card_is_refused() {
    let answer = format!("[{AGE},{SCENARIO}]");
    let c = Card::new(&[&answer], 1).await;
    let job = c.reviewed("op-review-002", json!({})).await;
    let seen = c.rev().await;
    let (s, j) = c
        .post(
            "update",
            json!({"op_id": "op-edit-0001", "base_rev": seen, "fields": {"description": "Rewritten."}}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let after = c.view().await;

    let (s, _) = c.accept("op-accept-011", job, 1, seen).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = c
        .post(
            "review",
            json!({"op_id": "op-review-012", "base_rev": seen}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    // The words it quotes are gone.
    let rev = c.rev().await;
    let (s, _) = c.accept("op-accept-012", job, 0, rev).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(c.view().await, after);
    let r = c.review().await;
    assert_eq!(r["findings"][0]["applies"], false);
    assert_eq!(r["findings"][0]["state"], "open");
    // The other still fits.
    let (s, _) = c.accept("op-accept-013", job, 1, rev).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(c.view().await["fields"]["scenario"], "At the gate.");
}

#[tokio::test]
async fn unsaved_changes_are_reviewed_but_not_saved() {
    let c = Card::new(&["[]"], 1).await;
    let before = c.view().await;
    let draft = json!({"scenario": "A draft of a gate.", "description": null});
    let first = c.reviewed("op-review-021", draft).await;
    let prompt = c.g.fake.requests()[0]["prompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(prompt.contains("A draft of a gate."), "{prompt}");
    assert!(!prompt.contains("She is 30."), "{prompt}");
    assert_eq!(c.view().await, before);
    let r = c.review().await;
    assert_eq!(r["readable"], true);
    assert_eq!(r["findings"], json!([]));
    assert_eq!(
        r["missing"],
        json!(["description", "personality", "mes_example"])
    );

    // The next review takes its place.
    let second = c.reviewed("op-review-022", json!({})).await;
    assert_eq!(c.review().await["generation"]["id"], second);
    assert!(!c.g.job(first).await["used_at"].is_null());
}

#[tokio::test]
async fn one_review_at_a_time_and_a_stopped_one_keeps_what_it_found() {
    let start = format!("[{AGE},");
    let c = Card::new(&[&start, " {", "\"kind\"", ":", " \"mis"], 400).await;
    let (_, j) = c.start("op-review-031", json!({})).await;
    let job = j["id"].as_i64().unwrap();
    c.g.wait(job, |j| j["output"].as_str().is_some_and(|o| !o.is_empty()))
        .await;
    assert_eq!(
        c.review().await["findings"],
        json!([]),
        "not before it ends"
    );
    let (s, _) = c.start("op-review-032", json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, again) = c.start("op-review-031", json!({})).await;
    assert_eq!(again["id"], job, "a retry is the same review");
    let rev = c.rev().await;
    let (s, _) = c.accept("op-accept-031", job, 0, rev).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let path = format!("/api/generations/{job}/cancel");
    send(
        &c.g.h.app,
        post_local(&path, json!({"op_id": "op-cancel-031"})),
    )
    .await;
    assert_eq!(c.g.finished(job).await["status"], "cancelled");
    let r = c.review().await;
    assert_eq!(r["findings"].as_array().unwrap().len(), 1, "{r}");
    let (s, _) = c.accept("op-accept-032", job, 0, rev).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn a_review_belongs_to_its_user_and_character_and_goes_with_it() {
    let answer = format!("[{AGE}]");
    let c = Card::new(&[&answer], 1).await;
    let job = c.reviewed("op-review-041", json!({})).await;
    let (s, _, j) = send(
        &c.g.h.app,
        post_local(
            "/api/characters",
            json!({"op_id": "op-new-0041", "fields": {"name": "Other", "description": "She is 30."}}),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{j}");
    let other = Card {
        id: j["id"].as_i64().unwrap(),
        g: c.g,
    };
    let (s, _) = other
        .accept("op-accept-041", job, 0, other.rev().await)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(other.review().await.is_null());

    // Another account sees neither the review nor the character.
    let (me, card) = (other.g.me, c.id);
    let store = &other.g.h.store;
    assert!(
        store
            .read(move |c| gens::review(c, me + 1, card))
            .await
            .unwrap()
            .is_none()
    );

    // Purging a character removes the reviews that quote it.
    let job = other.reviewed("op-review-042", json!({})).await;
    let id = other.id;
    let left = store
        .write(Durability::Full, move |tx| {
            use rt_store::trash::{self, Kind};
            let rev = rt_store::library::character(tx, me, id)?.rev;
            trash::delete(tx, me, Kind::Character, id, rev)?;
            assert!(trash::purge(tx, me, Kind::Character, id)?);
            Ok(tx.query_row(
                "SELECT (SELECT count(*) FROM generations WHERE id = ?1)
                      + (SELECT count(*) FROM generation_requests WHERE generation_id = ?1)",
                [job],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
}
