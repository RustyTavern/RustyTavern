// SPDX-License-Identifier: AGPL-3.0-or-later

use rt_core::tracker::{Field, templates};
use rt_store::chats::{AuthorKind, Part, PartKind};
use rt_store::conversation::{self as conv, Edit, NewTurn};
use rt_store::generations::{self as gens, End, Enqueue, GenKind, GenView};
use rt_store::library::{self, NewVersion};
use rt_store::rusqlite::{Connection, params};
use rt_store::trackers::{self, Imported, Plan, Seen, State, TrackerJob};
use rt_store::trash::{self, Kind};
use rt_store::users::{self, Role};
use rt_store::{Durability, Result, Store, StoreError, connections};
use serde_json::{Map, Value, json};

/// A user with a chat that starts with a greeting, inside one write.
struct W<'a> {
    c: &'a Connection,
    user: i64,
    chat: i64,
    connection: i64,
}

fn with(f: impl FnOnce(&W<'_>) -> Result<()> + Send + 'static) {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    rt.block_on(store.write(Durability::Normal, move |c| {
        let user = users::create(c, "alice", None, Role::User)?.unwrap().id;
        let card = json!({"spec": "chara_card_v2", "spec_version": "2.0",
            "data": {"name": "Mira", "first_mes": "Mira waves.", "description": ""}})
        .to_string();
        let (character, _) = library::create_character(
            c,
            user,
            false,
            &NewVersion {
                spec: "v2",
                name: "Mira",
                creator: None,
                image_hash: None,
                image_animated: false,
                card_json: card.as_bytes(),
                v2_companion: None,
                assets: None,
                source_ref: None,
                reason: "test",
            },
        )?;
        let connection = connections::create(
            c,
            user,
            &connections::NewConnection {
                name: "k",
                kind: "koboldcpp",
                base_url: "http://127.0.0.1:9/",
                caps: &json!({}),
            },
        )?
        .id;
        let chat = conv::create_chat(c, user, character, None)?.chat_id;
        f(&W {
            c,
            user,
            chat,
            connection,
        })
    }))
    .unwrap();
}

fn fields(key: &str) -> Vec<Field> {
    let t = templates().into_iter().find(|t| t.key == key).unwrap();
    t.fields
}

impl W<'_> {
    /// Makes a tracker of a template and turns it on. The scene's place is
    /// field 1 and its time field 2.
    fn on(&self, key: &str) -> i64 {
        let t = trackers::create(self.c, self.user, key, fields(key)).unwrap();
        trackers::turn(self.c, self.user, self.chat, t.id, true, 0).unwrap();
        t.id
    }

    fn say(&self, text: &str) -> i64 {
        conv::append(
            self.c,
            self.user,
            self.chat,
            &NewTurn {
                images: &[],
                author: AuthorKind::User,
                author_id: None,
                author_name: "Alice",
                text,
                parent_id: None,
                heard_by: &[],
                extra: None,
            },
        )
        .unwrap()
        .message
        .id
    }

    fn rev(&self, message: i64) -> i64 {
        conv::message(self.c, self.user, message).unwrap().rev
    }

    fn other_reply(&self, message: i64, text: &str) -> i64 {
        let part = Part {
            kind: PartKind::Text,
            content: text.into(),
        };
        conv::add_swipe(self.c, self.user, message, &[part])
            .unwrap()
            .0
    }

    fn show(&self, message: i64, swipe: i64) {
        conv::select_swipe(self.c, self.user, message, swipe, self.rev(message)).unwrap();
    }

    fn plan(&self, every: Option<usize>, again: bool) -> Option<Plan> {
        trackers::plan(self.c, self.user, self.chat, every, again, None).unwrap()
    }

    fn queue(&self, plan: Plan) -> GenView {
        let job = TrackerJob {
            message_id: plan.message_id,
            swipe_index: Some(plan.swipe_index),
            read: plan.read,
            trackers: plan.trackers,
            cast: plan.cast,
            then: plan.then,
            again: false,
            left: 0,
            auto: false,
            cut: false,
            failed: None,
        };
        let g = gens::enqueue(
            self.c,
            self.user,
            &Enqueue {
                chat_id: Some(self.chat),
                kind: GenKind::Text,
                target: None,
                connection_id: self.connection,
                request: json!({}),
                priority: gens::BACKGROUND_PRIORITY,
                revise: None,
                owner: gens::OWNER_TRACKER.into(),
                label: job.names(),
                detail: job.to_detail(),
            },
        )
        .unwrap();
        assert!(gens::start(self.c, g.id, None, None).unwrap());
        g
    }

    fn end(&self, g: &GenView, answer: &Value) -> GenView {
        gens::finish(self.c, g.id, End::Done, &answer.to_string(), None).unwrap()
    }

    /// Runs the update that a person would start now.
    fn update(&self, answer: Value) -> GenView {
        self.end(&self.queue(self.plan(None, false).unwrap()), &answer)
    }

    fn state(&self, tracker: i64) -> Option<State> {
        trackers::of_chat(self.c, self.user, self.chat)
            .unwrap()
            .into_iter()
            .find(|t| t.tracker.id == tracker)
            .unwrap()
            .state
    }

    fn values(&self, tracker: i64) -> Value {
        self.state(tracker)
            .map_or(Value::Null, |s| Value::Object(s.values))
    }

    fn edit(&self, tracker: i64, changes: Value) -> Result<State> {
        let seen = self.state(tracker).map(|s| Seen {
            id: s.id,
            rev: s.rev,
        });
        self.edit_seen(tracker, seen, changes)
    }

    fn edit_seen(&self, tracker: i64, seen: Option<Seen>, changes: Value) -> Result<State> {
        let changes = changes.as_object().unwrap();
        trackers::edit(self.c, self.user, self.chat, tracker, seen, changes)
    }

    fn count(&self, table: &str) -> i64 {
        self.c
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }
}

fn place(p: &str) -> Value {
    json!({ "scene": { "Place": p } })
}

#[test]
fn off_until_turned_on_and_states_wait_while_off() {
    with(|w| {
        let t = trackers::create(w.c, w.user, "scene", fields("scene"))?;
        assert_eq!(w.plan(None, false), None, "off by default");
        trackers::turn(w.c, w.user, w.chat, t.id, true, 0)?;
        w.update(place("docks"));
        assert_eq!(w.values(t.id), json!({"1": "docks"}));
        assert!(matches!(
            trackers::turn(w.c, w.user, w.chat, t.id, false, 0),
            Err(StoreError::Conflict { current_rev: 1, .. })
        ));
        trackers::turn(w.c, w.user, w.chat, t.id, false, 1)?;
        assert_eq!(w.state(t.id), None);
        assert!(w.edit_seen(t.id, None, json!({"1": "x"})).is_err());
        trackers::turn(w.c, w.user, w.chat, t.id, true, 2)?;
        assert_eq!(w.values(t.id), json!({"1": "docks"}));
        Ok(())
    });
}

#[test]
fn a_state_belongs_to_one_reply() {
    with(|w| {
        let t = w.on("scene");
        w.update(place("docks"));
        let m = w.say("We walk to the tavern.");
        w.update(place("tavern"));
        assert_eq!(w.values(t), json!({"1": "tavern"}));
        // Another reply has none of its own yet, so the one before counts.
        w.other_reply(m, "We walk to the castle.");
        assert_eq!(w.values(t), json!({"1": "docks"}));
        w.update(place("castle"));
        assert_eq!(w.values(t), json!({"1": "castle"}));
        w.show(m, 0);
        assert_eq!(w.values(t), json!({"1": "tavern"}));
        assert_eq!(w.plan(None, false), None, "up to date");
        // Deleting the message takes the state along, and brings it back.
        conv::delete_messages(w.c, w.user, w.chat, &[(m, w.rev(m))])?;
        assert_eq!(w.values(t), json!({"1": "docks"}));
        conv::undelete_messages(w.c, w.user, w.chat, &[m])?;
        conv::switch_head(w.c, w.user, w.chat, m, true)?;
        assert_eq!(w.values(t), json!({"1": "tavern"}));
        Ok(())
    });
}

#[test]
fn a_branch_shows_its_own_state() {
    with(|w| {
        let t = w.on("scene");
        let first = w.say("one");
        w.update(place("docks"));
        let left = w.say("left");
        w.update(place("left"));
        conv::switch_head(w.c, w.user, w.chat, first, true)?;
        assert_eq!(w.values(t), json!({"1": "docks"}));
        let right = w.say("right");
        assert_eq!(w.values(t), json!({"1": "docks"}), "not the other branch's");
        w.update(place("right"));
        w.say("on");
        assert_eq!(w.values(t), json!({"1": "right"}));
        conv::switch_head(w.c, w.user, w.chat, left, true)?;
        assert_eq!(w.values(t), json!({"1": "left"}));
        conv::switch_head(w.c, w.user, w.chat, right, true)?;
        assert_eq!(w.values(t), json!({"1": "right"}));
        Ok(())
    });
}

#[test]
fn removed_replies_keep_their_states_and_an_update_follows_its_reply() {
    with(|w| {
        let t = w.on("scene");
        let m = w.say("a");
        w.update(place("a"));
        w.other_reply(m, "b");
        w.update(place("b"));
        w.other_reply(m, "c");
        // While the update for the third reply runs, the first goes.
        let job = w.queue(w.plan(None, false).unwrap());
        let gone = conv::delete_swipe(w.c, w.user, m, 0, w.rev(m))?.removed;
        assert_eq!(w.count("tracker_states"), 1);
        let back = w.queue_free_restore(m, &gone)?;
        conv::delete_swipe(w.c, w.user, m, 0, back)?;
        w.end(&job, &place("c"));
        assert_eq!(w.values(t), json!({"1": "c"}));
        w.show(m, 0);
        assert_eq!(w.values(t), json!({"1": "b"}));
        // Keeping one moves the others out with their states.
        w.other_reply(m, "d");
        let job = w.queue(w.plan(None, false).unwrap());
        let removed = conv::keep_swipe(w.c, w.user, m, 1, w.rev(m))?.removed;
        assert_eq!(w.values(t), json!({"1": "c"}));
        let done = w.end(&job, &place("d"));
        assert_eq!(
            (done.status.as_str(), done.used_at.is_some()),
            ("done", true)
        );
        assert_eq!(w.count("tracker_states"), 1, "its reply is gone");
        conv::restore_swipes(w.c, w.user, m, &removed, w.rev(m))?;
        w.show(m, 0);
        assert_eq!(w.values(t), json!({"1": "b"}));
        w.show(m, 1);
        assert_eq!(w.values(t), json!({"1": "c"}));
        Ok(())
    });
}

impl W<'_> {
    /// Puts replies back and returns the message's new revision.
    fn queue_free_restore(&self, m: i64, ids: &[i64]) -> Result<i64> {
        Ok(
            conv::restore_swipes(self.c, self.user, m, ids, self.rev(m))?
                .message
                .rev,
        )
    }
}

#[test]
fn a_bad_answer_keeps_the_last_state_and_can_be_tried_again() {
    with(|w| {
        let (scene, stats) = (w.on("scene"), w.on("stats"));
        w.update(place("docks"));
        w.say("Mira is hurt.");
        let answer = json!({"scene": {"Place": "alley"},
            "stats": {"Characters": {"Mira": {"Health": 500}}}});
        let g = w.update(answer);
        assert_eq!(g.status, "error");
        let error = g.error.unwrap();
        assert!(error.contains("\"stats\" was not updated and keeps its last state"));
        assert!(error.contains("from 0 to 100"), "{error}");
        assert!(!error.contains("scene"));
        assert_eq!(w.values(scene), json!({"1": "alley"}));
        assert_eq!(w.values(stats), json!({"5": {"Mira": {}, "You": {}}}));
        let shown = trackers::job_shown(w.c, w.user, w.chat)?.unwrap().0;
        assert_eq!(shown.id, g.id);
        // Not on its own, about the same message. By hand, only what failed.
        assert_eq!(w.plan(Some(1), false), None);
        let plan = w.plan(None, false).unwrap();
        assert_eq!(plan.trackers.len(), 1);
        assert_eq!(plan.trackers[0].id, stats);
        w.end(
            &w.queue(plan),
            &json!({"stats": {"Characters": {"Mira": {"Health": 50}}}}),
        );
        assert_eq!(
            w.values(stats),
            json!({"5": {"Mira": {"1": 50}, "You": {}}})
        );
        assert_eq!(trackers::job_shown(w.c, w.user, w.chat)?, None);
        Ok(())
    });
}

#[test]
fn automatic_updates_count_messages_since_the_last_state_or_try() {
    with(|w| {
        w.on("scene");
        assert!(w.plan(Some(2), false).is_none(), "one message");
        w.say("1");
        let plan = w.plan(Some(2), false).unwrap();
        assert_eq!(plan.messages.len(), 2);
        w.end(&w.queue(plan), &place("a"));
        let hidden = w.say("2");
        let hide = Edit {
            hidden: Some(true),
            ..Edit::default()
        };
        conv::edit(w.c, w.user, hidden, w.rev(hidden), &hide)?;
        w.say("3");
        assert!(w.plan(Some(2), false).is_none(), "one is hidden");
        w.say("4");
        let plan = w.plan(Some(2), false).unwrap();
        assert_eq!(plan.messages.len(), 2);
        // Stopped by a person: not again until there is more.
        let g = w.queue(plan);
        gens::finish(w.c, g.id, End::Cancelled, "", None)?;
        w.say("5");
        assert!(w.plan(Some(2), false).is_none());
        w.say("6");
        assert_eq!(w.plan(Some(2), false).unwrap().messages.len(), 4);
        Ok(())
    });
}

#[test]
fn an_edit_counts_and_the_next_update_starts_from_it() {
    with(|w| {
        let t = w.on("scene");
        // Before any update: the state starts with the person.
        let s = w.edit(t, json!({"1": "my place"}))?;
        assert!(s.edited);
        let plan = w.plan(None, false).unwrap();
        assert_eq!(json!(plan.trackers[0].values), json!({"1": "my place"}));
        w.end(&w.queue(plan), &json!({"scene": {"Time": "noon"}}));
        assert_eq!(w.values(t), json!({"1": "my place", "2": "noon"}));
        w.say("later");
        let plan = w.plan(None, false).unwrap();
        assert_eq!(
            json!(plan.trackers[0].values),
            json!({"1": "my place", "2": "noon"})
        );
        assert_eq!(plan.messages.len(), 1);
        // A value that does not fit, and a state somebody else changed.
        assert!(matches!(
            w.edit(t, json!({"4": 5})),
            Err(StoreError::Invalid(_))
        ));
        let old = Some(Seen {
            id: s.id,
            rev: s.rev,
        });
        let Err(StoreError::Conflict { current, .. }) = w.edit_seen(t, old, json!({"1": "x"}))
        else {
            panic!("a conflict")
        };
        assert_eq!(current.unwrap()["values"]["2"], "noon");
        assert!(w.edit_seen(t, None, json!({"1": "x"})).is_err());
        Ok(())
    });
}

#[test]
fn an_edit_during_an_update_wins_over_it() {
    with(|w| {
        let t = w.on("scene");
        w.update(json!({"scene": {"Place": "docks", "Time": "dusk"}}));
        w.say("on");
        // On the state the update started from.
        let g = w.queue(w.plan(None, false).unwrap());
        w.edit(t, json!({"1": "pier"}))?;
        let answer = json!({"scene": {"Place": "tavern", "Time": "night"}});
        assert_eq!(w.end(&g, &answer).status, "done");
        assert_eq!(w.values(t), json!({"1": "pier", "2": "night"}));
        // Written anew from an edit, with another edit meanwhile.
        w.edit(t, json!({"2": "dawn"}))?;
        let g = w.queue(w.plan(None, true).unwrap());
        w.edit(t, json!({"4": ["Ash"]}))?;
        w.end(
            &g,
            &json!({"scene": {"Present": ["Bo"], "Weather": "rain"}}),
        );
        let all = json!({"1": "pier", "2": "dawn", "3": "rain", "4": ["Ash"]});
        assert_eq!(w.values(t), all);
        assert!(w.state(t).unwrap().edited);
        Ok(())
    });
}

#[test]
fn an_edit_and_an_answer_that_are_too_long_together() {
    with(|w| {
        let t = w.on("stats");
        w.say("on");
        let g = w.queue(w.plan(None, false).unwrap());
        let who = &trackers::get(w.c, w.user, t)?.fields[0];
        let what = who
            .fields
            .iter()
            .find(|f| f.kind == rt_core::tracker::FieldKind::List)
            .unwrap();
        let long = vec!["x".repeat(300); 60];
        let (id, inner) = (who.id.to_string(), what.id.to_string());
        w.edit(t, json!({ id: { "Ash": { inner: long } } }))?;
        let mine = w.values(t);
        let done = w.end(
            &g,
            &json!({ "stats": { &who.name: { "Bo": { &what.name: long } } } }),
        );
        assert_eq!(done.status, "error");
        assert!(done.error.unwrap().contains("KB long"));
        assert_eq!(w.values(t), mine);
        Ok(())
    });
}

#[test]
fn a_continued_message_is_read_again_from_the_state_before() {
    with(|w| {
        let t = w.on("scene");
        w.update(place("docks"));
        let m = w.say("We go");
        w.update(json!({"scene": {"Time": "noon"}}));
        let more = Edit {
            text: Some("We go to the tavern".into()),
            ..Edit::default()
        };
        conv::edit(w.c, w.user, m, w.rev(m), &more)?;
        let plan = w.plan(Some(1), false).unwrap();
        assert_eq!(json!(plan.trackers[0].values), json!({"1": "docks"}));
        assert_eq!(plan.messages, [m]);
        w.end(&w.queue(plan), &place("tavern"));
        assert_eq!(w.values(t), json!({"1": "tavern"}));
        Ok(())
    });
}

#[test]
fn a_restart_runs_the_update_again() {
    with(|w| {
        let t = w.on("scene");
        let g = w.queue(w.plan(None, false).unwrap());
        gens::flush(w.c, g.id, "{\"sce")?;
        gens::recover(w.c)?;
        let g = gens::get(w.c, w.user, g.id)?;
        assert_eq!((g.status.as_str(), g.output.as_str()), ("queued", ""));
        gens::start(w.c, g.id, None, None)?;
        w.end(&g, &place("docks"));
        assert_eq!(w.values(t), json!({"1": "docks"}));
        Ok(())
    });
}

#[test]
fn a_tracker_deleted_or_changed_during_an_update() {
    with(|w| {
        let (a, b) = (w.on("scene"), w.on("scene"));
        let plan = w.plan(None, false).unwrap();
        // The model has to tell them apart.
        assert_eq!(plan.trackers[1].name, "scene 2");
        let g = w.queue(plan);
        trash::delete(w.c, w.user, Kind::Tracker, a, 1)?;
        let mut fields = trackers::get(w.c, w.user, b)?.fields;
        fields.remove(1);
        fields[0].name = "Where".into();
        trackers::update(w.c, w.user, b, 1, None, Some(fields))?;
        let answer = json!({"scene": {"Place": "a"}, "scene 2": {"Place": "b", "Time": "x"}});
        assert_eq!(w.end(&g, &answer).status, "done");
        assert_eq!(w.values(b), json!({"1": "b"}));
        assert_eq!(w.count("tracker_states"), 1);
        // A field that comes back does not get the old one's values.
        let mut fields = trackers::get(w.c, w.user, b)?.fields;
        fields.push(Field {
            id: 0,
            ..fields[0].clone()
        });
        fields.last_mut().unwrap().name = "Time".into();
        let t = trackers::update(w.c, w.user, b, 2, Some("Place"), Some(fields))?;
        assert_eq!(t.fields.last().unwrap().id, 6);
        Ok(())
    });
}

#[test]
fn purging_a_tracker_or_a_chat_takes_everything_along() {
    with(|w| {
        let (a, b) = (w.on("scene"), w.on("stats"));
        let m = w.say("x");
        let both = json!({"scene": {"Place": "p"}, "stats": {"Characters": {"Mira": {}}}});
        w.update(both);
        w.other_reply(m, "y");
        let removed = conv::delete_swipe(w.c, w.user, m, 0, w.rev(m))?.removed;
        w.update(place("q"));
        trash::delete(w.c, w.user, Kind::Tracker, a, 1)?;
        trash::restore(w.c, w.user, Kind::Tracker, a)?;
        assert_eq!(w.values(a), json!({"1": "q"}));
        let names: Vec<_> = trackers::on_in(w.c, w.chat)?.iter().map(|t| t.id).collect();
        assert_eq!(names, [a, b]);
        trash::delete(w.c, w.user, Kind::Tracker, a, 3)?;
        assert!(trash::purge(w.c, w.user, Kind::Tracker, a)?);
        // A reply that comes back has only the tracker that is left.
        conv::restore_swipes(w.c, w.user, m, &removed, w.rev(m))?;
        let left: i64 = w.c.query_row(
            "SELECT count(*) FROM tracker_states WHERE tracker_id <> ?1",
            params![a],
            |r| r.get(0),
        )?;
        assert_eq!((w.count("tracker_states"), left), (2, 2));
        trash::delete(
            w.c,
            w.user,
            Kind::Chat,
            w.chat,
            conv::chat_rev(w.c, w.user, w.chat)?,
        )?;
        assert!(trash::purge(w.c, w.user, Kind::Chat, w.chat)?);
        assert_eq!(
            (w.count("tracker_states"), w.count("chat_trackers")),
            (0, 0)
        );
        assert_eq!(
            trackers::list(w.c, w.user)?.len(),
            1,
            "a tracker is not the chat's"
        );
        Ok(())
    });
}

#[test]
fn copies_of_a_chat_have_the_states_of_their_messages() {
    with(|w| {
        let t = w.on("scene");
        let m = w.say("one");
        w.update(place("one"));
        w.other_reply(m, "uno");
        w.edit(t, json!({"1": "uno"}))?;
        w.say("two");
        w.update(place("two"));
        let of = |chat: i64| {
            let all = trackers::of_chat(w.c, w.user, chat).unwrap();
            json!(all[0].state.as_ref().map(|s| &s.values))
        };
        let whole = conv::duplicate(w.c, w.user, w.chat, None)?.chat_id;
        assert_eq!(of(whole), json!({"1": "two"}));
        let branch = conv::duplicate(w.c, w.user, w.chat, Some(m))?.chat_id;
        assert_eq!(of(branch), json!({"1": "uno"}));
        // Each has its own from here on.
        let s = trackers::of_chat(w.c, w.user, branch)?
            .remove(0)
            .state
            .unwrap();
        let seen = Some(Seen {
            id: s.id,
            rev: s.rev,
        });
        let changes = json!({"1": "changed"});
        trackers::edit(w.c, w.user, branch, t, seen, changes.as_object().unwrap())?;
        assert_eq!(of(whole), json!({"1": "two"}));

        let file = trackers::export(w.c, w.user, w.chat)?;
        assert_eq!(file.trackers.len(), 1);
        let places: Vec<_> = file
            .states
            .iter()
            .map(|s| &s.values["scene"]["Place"])
            .collect();
        assert_eq!(places, ["one", "uno", "two"]);
        // The same tracker is found again, one with other fields is not.
        let (name, fields) = file.trackers[0].clone();
        assert_eq!(trackers::find_or_create(w.c, w.user, &name, fields)?.id, t);
        let other = trackers::find_or_create(w.c, w.user, &name, self::fields("stats"))?;
        assert_ne!(other.id, t);
        Ok(())
    });
}

#[test]
fn a_file_says_which_states_no_model_has_read_up_to() {
    with(|w| {
        let t = w.on("scene");
        w.say("one");
        w.update(json!({"scene": {"Place": "docks", "Time": "noon"}}));
        w.edit(t, json!({"3": "rain"}))?;
        let two = w.say("two");
        w.edit(t, json!({"2": "night"}))?;
        let file = trackers::export(w.c, w.user, w.chat)?;
        // An edit to what a model wrote does not undo the reading.
        let by_hand: Vec<_> = file.states.iter().map(|s| s.by_hand.len()).collect();
        assert_eq!(by_hand, [0, 1]);
        assert_eq!(file.states[1].by_hand, ["scene"]);

        // Stored again as from a file.
        let tracker = trackers::get(w.c, w.user, t)?;
        let at = |i: usize| file.states[i].values["scene"].as_object().unwrap();
        w.c.execute("DELETE FROM tracker_states", [])?;
        for (i, s) in file.states.iter().enumerate() {
            let state = match i {
                0 => Imported::Read(at(0)),
                _ => Imported::ByHand {
                    before: Some(at(0)),
                    now: at(1),
                },
            };
            trackers::import_state(w.c, w.chat, s.message_id, s.swipe_index, &tracker, state)?;
        }
        let now = json!({"1": "docks", "2": "night", "3": "rain"});
        assert_eq!(w.values(t), now);
        assert!(w.state(t).unwrap().edited);
        let plan = w.plan(None, false).unwrap();
        assert_eq!(plan.messages, [two], "the first one was read");
        // What the person wrote stays where the model changes nothing.
        w.end(&w.queue(plan), &json!({"scene": {"Place": "tavern"}}));
        let now = json!({"1": "tavern", "2": "night", "3": "rain"});
        assert_eq!(w.values(t), now);
        assert_eq!(w.plan(None, false), None);
        Ok(())
    });
}

#[test]
fn a_file_says_which_messages_changed_after_an_update_read_them() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(100));
        let m = w.say("Mira loses 10.");
        w.update(health(90));
        let outdated = || {
            let file = trackers::export(w.c, w.user, w.chat).unwrap();
            let last = file.states.last().unwrap().clone();
            assert!(last.by_hand.is_empty());
            assert!(file.states[0].outdated.is_empty(), "read as it is");
            last
        };
        assert!(outdated().outdated.is_empty());
        let text = |text: &str| {
            let edit = Edit {
                text: Some(text.into()),
                ..Edit::default()
            };
            conv::edit(w.c, w.user, m, w.rev(m), &edit).unwrap();
        };
        text("Mira loses 30.");
        // The state as it is, also when nobody changed it.
        let state = outdated();
        assert_eq!(state.outdated, state.values);
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        let first = trackers::export(w.c, w.user, w.chat)?.states[0].clone();
        let last = outdated();
        assert_ne!(last.outdated, last.values);

        // From a file, the next update starts where it would have here.
        let here = w.plan(None, false).unwrap();
        let tracker = trackers::get(w.c, w.user, t)?;
        let of = |values: &Map<String, Value>| values["stats"].as_object().unwrap().clone();
        let import = |edited: bool| {
            w.c.execute("DELETE FROM tracker_states", []).unwrap();
            let (read, now) = (of(&last.outdated), of(&last.values));
            let now = if edited { &now } else { &read };
            for (s, state) in [
                (&first, Imported::Read(&of(&first.values))),
                (&last, Imported::Outdated { read: &read, now }),
            ] {
                let (id, swipe) = (s.message_id, s.swipe_index);
                trackers::import_state(w.c, w.chat, id, swipe, &tracker, state).unwrap();
            }
        };
        import(false);
        assert!(!w.state(t).unwrap().edited);
        assert_eq!(w.values(t), json!({"5": {"Mira": {"1": 90}, "You": {}}}));
        let plan = w.plan(None, false).unwrap();
        assert_eq!(plan.messages, [m]);
        let from = json!({"5": {"Mira": {"1": 100}, "You": {}}});
        assert_eq!(json!(plan.trackers[0].values), from);

        import(true);
        assert!(w.state(t).unwrap().edited);
        let plan = w.plan(None, false).unwrap();
        assert_eq!(plan.messages, here.messages);
        assert_eq!(plan.trackers[0].values, here.trackers[0].values);
        // A second copy still says so.
        assert_eq!(outdated().outdated, last.outdated);
        // What the person wrote stays, and the message counts once.
        w.end(&w.queue(plan), &health(70));
        let now = json!({"5": {"Ash": {"1": 7}, "Mira": {"1": 70}, "You": {}}});
        assert_eq!(w.values(t), now);
        assert_eq!(w.plan(None, false), None);
        assert!(outdated().outdated.is_empty());
        Ok(())
    });
}

#[test]
fn hand_changes_from_a_file_stay_when_the_message_is_edited_later() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(100));
        let m = w.say("Mira loses 10.");
        w.update(health(90));
        let exported = || {
            let file = trackers::export(w.c, w.user, w.chat).unwrap();
            let last = file.states.last().unwrap().clone();
            assert!(last.by_hand.is_empty());
            last
        };
        assert!(exported().changed.is_empty(), "nobody changed it");
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        let last = exported();
        assert!(last.outdated.is_empty(), "read as it is");
        let text = |text: &str| {
            let edit = Edit {
                text: Some(text.into()),
                ..Edit::default()
            };
            conv::edit(w.c, w.user, m, w.rev(m), &edit).unwrap();
        };
        text("Mira loses 30.");
        let here = w.plan(None, false).unwrap();
        let outdated = exported();
        assert!(outdated.changed.is_empty(), "named once");
        assert_eq!(outdated.outdated, last.changed);
        text("Mira loses 10.");

        let tracker = trackers::get(w.c, w.user, t)?;
        w.c.execute("DELETE FROM tracker_states WHERE message_id = ?1", [m])?;
        let of = |values: &Map<String, Value>| values["stats"].as_object().unwrap().clone();
        let (read, now) = (of(&last.changed), of(&last.values));
        let state = Imported::Changed {
            read: &read,
            now: &now,
        };
        trackers::import_state(w.c, w.chat, m, last.swipe_index, &tracker, state)?;
        assert!(w.state(t).unwrap().edited);
        assert_eq!(w.plan(None, false), None, "the model has read it");
        assert_eq!(exported(), last, "a second copy still says so");

        text("Mira loses 30.");
        let plan = w.plan(None, false).unwrap();
        assert_eq!(plan.messages, [m]);
        let from = json!({"5": {"Ash": {"1": 7}, "Mira": {"1": 100}, "You": {}}});
        assert_eq!(json!(plan.trackers[0].values), from);
        assert_eq!(plan.trackers[0].values, here.trackers[0].values);
        w.end(&w.queue(plan), &health(70));
        let now = json!({"5": {"Ash": {"1": 7}, "Mira": {"1": 70}, "You": {}}});
        assert_eq!(w.values(t), now);
        // Still theirs after the message was read again.
        let who = &exported().changed["stats"]["Characters"];
        assert_eq!((&who["Mira"]["Health"], who.get("Ash")), (&json!(70), None));
        Ok(())
    });
}

#[test]
fn an_edit_stays_on_its_branch_and_reply() {
    with(|w| {
        let t = w.on("scene");
        let first = w.say("one");
        w.update(place("docks"));
        let m = w.say("left: to the tavern");
        w.other_reply(m, "left: to the inn");
        w.edit(t, json!({"1": "inn"}))?;
        assert_eq!(w.values(t), json!({"1": "inn"}));
        assert_eq!(w.state(t).unwrap().message_id, m);
        w.show(m, 0);
        assert_eq!(w.values(t), json!({"1": "docks"}));
        conv::switch_head(w.c, w.user, w.chat, first, true)?;
        w.say("right: we stay");
        assert_eq!(w.values(t), json!({"1": "docks"}));
        Ok(())
    });
}

#[test]
fn what_an_update_finds_shows_through_later_edits() {
    with(|w| {
        let t = w.on("scene");
        w.say("We are at the docks, in the rain.");
        let g = w.queue(w.plan(None, false).unwrap());
        let dark = w.say("It gets dark.");
        w.edit(t, json!({"2": "night", "3": "fog"}))?;
        let last = w.say("Ash comes along.");
        w.edit(t, json!({"4": ["Ash"], "3": null}))?;
        // The update knows nothing of either edit.
        let answer = json!({"scene": {"Place": "docks", "Weather": "rain", "Time": "noon"}});
        w.end(&g, &answer);
        let all = json!({"1": "docks", "2": "night", "4": ["Ash"]});
        assert_eq!(w.values(t), all);
        // The next one reads every message no model has read.
        let plan = w.plan(None, false).unwrap();
        assert_eq!(plan.messages, [last, dark]);
        assert_eq!(json!(plan.trackers[0].values), all);
        w.end(&w.queue(plan), &json!({}));
        assert_eq!(w.values(t), all, "an emptied field stays empty");
        assert_eq!(w.plan(None, false), None);
        // A file has the same.
        let file = trackers::export(w.c, w.user, w.chat)?;
        assert_eq!(
            file.states.last().unwrap().values["scene"]["Place"],
            "docks"
        );
        assert_eq!(file.states[1].values["scene"]["Place"], "docks");
        Ok(())
    });
}

#[test]
fn a_file_has_what_the_trackers_show_at_every_message_and_reply() {
    with(|w| {
        let scene = w.on("scene");
        let stats = w.on("stats");
        w.say("At the docks.");
        w.edit(scene, json!({"1": "docks", "3": "fog"}))?;
        let fork = w.say("It gets dark.");
        w.edit(scene, json!({"2": "night"}))?;
        w.edit(stats, json!({"5": {"Ash": {"1": 90}}}))?;
        // One branch: two replies, a deleted message and an emptied field.
        let replies = w.say("To the tavern.");
        w.edit(scene, json!({"1": "tavern"}))?;
        w.other_reply(replies, "To the inn.");
        w.edit(scene, json!({"1": "inn"}))?;
        let gone = w.say("The sun comes up.");
        w.edit(scene, json!({"2": "morning"}))?;
        w.say("The fog lifts.");
        w.edit(scene, json!({"3": null}))?;
        conv::delete_messages(w.c, w.user, w.chat, &[(gone, w.rev(gone))])?;
        // The other one: an update, with changes by hand after it.
        conv::switch_head(w.c, w.user, w.chat, fork, true)?;
        w.say("We stay.");
        w.update(json!({"scene": {"Place": "pier", "Weather": "rain"}}));
        w.edit(scene, json!({"2": "dawn"}))?;
        w.say("Ash is hurt.");
        w.edit(stats, json!({"5": {"Ash": {"1": 40}}}))?;
        w.say("It clears up.");
        w.edit(scene, json!({"3": "sun"}))?;

        let states = trackers::export(w.c, w.user, w.chat)?.states;
        let at = |message, swipe| {
            let found = states
                .iter()
                .find(|s| (s.message_id, s.swipe_index) == (message, swipe));
            &found.unwrap().values["scene"]
        };
        assert_eq!(at(replies, 0)["Place"], "tavern");
        assert_eq!(at(replies, 1)["Place"], "inn");
        let mut compared = 0;
        for s in states.iter().filter(|s| s.message_id != gone) {
            w.show(s.message_id, s.swipe_index);
            conv::switch_head(w.c, w.user, w.chat, s.message_id, true)?;
            // What a state follows depends on the replies shown above it.
            let file = trackers::export(w.c, w.user, w.chat)?;
            let now = file
                .states
                .iter()
                .find(|n| (n.message_id, n.swipe_index) == (s.message_id, s.swipe_index))
                .unwrap();
            for (name, values) in &now.values {
                let id = if name == "scene" { scene } else { stats };
                let shown = w.state(id).unwrap().values;
                let shown =
                    rt_core::tracker::by_name(&trackers::get(w.c, w.user, id)?.fields, &shown);
                assert_eq!(values, &Value::Object(shown), "{name} at {}", s.message_id);
                compared += 1;
            }
        }
        assert_eq!(compared, 10, "states compared");
        Ok(())
    });
}

#[test]
fn a_tracker_is_not_asked_about_messages_it_has_read() {
    with(|w| {
        let scene = w.on("scene");
        w.say("1");
        w.say("2");
        w.update(place("docks"));
        let stats = w.on("stats");
        let last = w.say("3");
        for every in [None, Some(1)] {
            let plan = w.plan(every, false).unwrap();
            assert_eq!(plan.trackers.len(), 1);
            assert_eq!(plan.trackers[0].id, scene);
            assert_eq!(plan.messages, [last]);
            assert_eq!(plan.then, [stats]);
        }
        w.update(place("tavern"));
        let plan = w.plan(Some(1), false).unwrap();
        assert_eq!(plan.trackers[0].id, stats);
        assert_eq!(plan.messages.len(), 4);
        assert!(plan.then.is_empty());
        let failed = w.end(&w.queue(plan), &json!("no"));
        assert_eq!(failed.status, "error");
        // From here on each goes on from its own last state, and a failure
        // shows until its tracker was asked again.
        w.say("4");
        w.update(json!({}));
        let shown = trackers::job_shown(w.c, w.user, w.chat)?.unwrap().0;
        assert_eq!(shown.id, failed.id);
        w.update(json!({}));
        assert_eq!(trackers::job_shown(w.c, w.user, w.chat)?, None);
        w.say("5");
        assert_eq!(w.plan(Some(1), false).unwrap().trackers.len(), 2);
        Ok(())
    });
}

#[test]
fn a_cut_answer_fails_for_the_tracker_it_did_not_finish() {
    with(|w| {
        let (scene, stats) = (w.on("scene"), w.on("stats"));
        let g = w.queue(w.plan(None, false).unwrap());
        gens::cut_job(w.c, g.id)?;
        let out = r#"{"scene": {"Place": "docks"}}
            {"stats": {"Characters": {"Mira": {"Health": 5"#;
        let done = gens::finish(w.c, g.id, End::Done, out, None)?;
        assert_eq!(done.status, "error");
        assert!(done.error.unwrap().contains("token limit"));
        assert_eq!(w.values(scene), json!({"1": "docks"}));
        assert_eq!(w.values(stats), Value::Null);
        // Queued again after a restart, the next answer is a new one.
        let g = w.queue(w.plan(None, false).unwrap());
        gens::cut_job(w.c, g.id)?;
        gens::recover(w.c)?;
        gens::start(w.c, g.id, None, None)?;
        assert_eq!(w.end(&g, &json!({})).status, "done");
        Ok(())
    });
}

#[test]
fn a_tracker_turned_off_or_deleted_needs_no_update() {
    with(|w| {
        let (a, b) = (w.on("scene"), w.on("stats"));
        let g = w.queue(w.plan(None, false).unwrap());
        trackers::turn(w.c, w.user, w.chat, a, false, 1)?;
        let answer = json!({"scene": {"Place": "docks"}});
        assert_eq!(w.end(&g, &answer).status, "done");
        assert_eq!(w.count("tracker_states"), 1, "only of the one that is on");
        // Still waiting, it goes once nothing needs it.
        w.say("on");
        let g = w.queue(w.plan(None, false).unwrap());
        assert!(gens::requeue(w.c, g.id)?);
        trash::delete(w.c, w.user, Kind::Tracker, b, 1)?;
        assert_eq!(gens::get(w.c, w.user, g.id)?.status, "cancelled");
        Ok(())
    });
}

fn health(n: i64) -> Value {
    json!({"stats": {"Characters": {"Mira": {"Health": n}}}})
}

#[test]
fn a_message_read_again_counts_once_beside_an_edit() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(100));
        let m = w.say("Mira loses 10.");
        w.update(health(90));
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        let go_on = |text: &str| {
            let edit = Edit {
                text: Some(text.into()),
                ..Edit::default()
            };
            conv::edit(w.c, w.user, m, w.rev(m), &edit).unwrap();
        };
        // Each time from the state before, and never without the edit.
        for text in ["Mira loses 10. She sits.", "Mira loses 10. She stands."] {
            go_on(text);
            let p = w.plan(None, false).unwrap();
            let from = json!({"5": {"Ash": {"1": 7}, "Mira": {"1": 100}, "You": {}}});
            assert_eq!(json!(p.trackers[0].values), from, "{text}");
            w.end(&w.queue(p), &health(90));
            let now = json!({"5": {"Ash": {"1": 7}, "Mira": {"1": 90}, "You": {}}});
            assert_eq!(w.values(t), now, "{text}");
        }
        // The same for an edit while the model reads.
        go_on("Mira loses 10. She sleeps.");
        let g = w.queue(w.plan(None, false).unwrap());
        w.edit(t, json!({"5": {"Ash": {"1": 8}}}))?;
        w.end(&g, &health(85));
        let now = json!({"5": {"Ash": {"1": 8}, "Mira": {"1": 85}, "You": {}}});
        assert_eq!(w.values(t), now);
        let p = w.plan(None, true).unwrap();
        let from = json!({"5": {"Ash": {"1": 8}, "Mira": {"1": 100}, "You": {}}});
        assert_eq!(json!(p.trackers[0].values), from);
        Ok(())
    });
}

#[test]
fn a_failing_tracker_does_not_hold_up_the_others() {
    with(|w| {
        let a = w.on("scene");
        w.update(place("docks"));
        w.say("Mira stumbles.");
        let b = w.on("stats");
        let mut asked = Vec::new();
        for _ in 0..4 {
            let p = w.plan(None, false).unwrap();
            assert_eq!((p.trackers.len(), p.then.len()), (1, 1));
            asked.push(p.trackers[0].id);
            w.end(&w.queue(p), &json!("no"));
        }
        assert_eq!(asked, [a, b, a, b]);
        Ok(())
    });
}

#[test]
fn writing_anew_reaches_every_tracker() {
    with(|w| {
        let a = w.on("scene");
        w.update(place("docks"));
        w.say("Mira stumbles.");
        let b = w.on("stats");
        w.update(json!({}));
        w.update(json!({}));
        assert_eq!(w.plan(None, false), None);
        let mut asked = Vec::new();
        for _ in 0..2 {
            let p = w.plan(None, true).unwrap();
            asked.push(p.trackers[0].id);
            w.end(&w.queue(p), &json!({}));
        }
        asked.sort_unstable();
        assert_eq!(asked, [a, b]);
        Ok(())
    });
}

#[test]
fn an_edit_to_values_that_changed_further_up_is_a_conflict() {
    with(|w| {
        let t = w.on("scene");
        w.say("Mira waits.");
        w.update(json!({"scene": {"Present": ["Mira"]}}));
        let bo = w.say("Bo comes in.");
        let g = w.queue(w.plan(None, false).unwrap());
        w.say("It gets dark.");
        let s = w.edit(t, json!({"2": "night"}))?;
        let seen = Some(Seen {
            id: s.id,
            rev: s.rev,
        });
        assert_eq!(w.state(t).unwrap().rev, s.rev, "nothing changed yet");
        w.end(&g, &json!({"scene": {"Present": ["Mira", "Bo"]}}));
        let add = json!({"4": ["Mira", "Ash"]});
        let refused = w.edit_seen(t, seen, add.clone());
        let Err(StoreError::Conflict {
            current: Some(now), ..
        }) = refused
        else {
            panic!("{refused:?}");
        };
        assert_eq!(now["values"]["4"], json!(["Mira", "Bo"]));

        // Another reply further up is another state too.
        let before = w.state(t).unwrap().rev;
        let other = w.other_reply(bo, "Nobody comes.");
        w.show(bo, other);
        let after = w.state(t).unwrap();
        assert_eq!(after.values["4"], json!(["Mira"]));
        assert_ne!(after.rev, before);
        w.edit(t, add)?;
        Ok(())
    });
}

#[test]
fn many_failing_trackers_are_asked_once_each() {
    with(|w| {
        for i in 0..22 {
            let name = format!("t{i}");
            let t = trackers::create(w.c, w.user, &name, fields("scene"))?;
            trackers::turn(w.c, w.user, w.chat, t.id, true, 0)?;
            w.update(json!({ name: {"Place": "x"} }));
            trackers::turn(w.c, w.user, w.chat, t.id, false, 1)?;
            w.say("On they go.");
        }
        for t in trackers::list(w.c, w.user)? {
            trackers::turn(w.c, w.user, w.chat, t.id, true, 2)?;
        }
        let mut n = 0;
        while let Some(p) = w.plan(Some(1), false) {
            n += 1;
            assert!(n <= 22, "asked again about the same message");
            w.end(&w.queue(p), &json!("no"));
        }
        assert_eq!(n, 22);
        Ok(())
    });
}

fn wears(what: Value) -> Value {
    json!({"outfit": {"Characters": {"Mira": {"Wears": what}}}})
}

#[test]
fn the_first_update_fills_in_who_is_in_the_chat() {
    with(|w| {
        // Ids: 1 and 2 are the fields for each, 3 is the set.
        let t = w.on("outfit");
        w.update(wears(json!("a red dress")));
        assert_eq!(
            w.values(t),
            json!({"3": {"Mira": {"1": "a red dress"}, "You": {}}})
        );
        // Who was taken out stays out.
        w.edit(t, json!({"3": {"You": null}}))?;
        w.say("I look at you.");
        w.update(json!({}));
        assert_eq!(w.values(t), json!({"3": {"Mira": {"1": "a red dress"}}}));
        Ok(())
    });
}

#[test]
fn a_name_taken_out_while_the_first_message_is_read_again_stays_out() {
    with(|w| {
        let t = w.on("outfit");
        w.update(wears(json!("a red dress")));
        let job = w.queue(w.plan(None, true).unwrap());
        w.edit(t, json!({"3": {"You": null}}))?;
        w.end(&job, &wears(json!("a red dress")));
        assert_eq!(w.values(t), json!({"3": {"Mira": {"1": "a red dress"}}}));
        Ok(())
    });
}

#[test]
fn a_name_added_by_hand_in_another_case_is_listed_once() {
    for (answer, want) in [
        (json!({}), json!({"1": "a blue coat"})),
        (
            json!({"outfit": {"Characters": {"Mira": {"Wears": "a red dress", "State of clothes": "wet"}}}}),
            json!({"1": "a blue coat", "2": "wet"}),
        ),
    ] {
        with(move |w| {
            let t = w.on("outfit");
            let job = w.queue(w.plan(None, false).unwrap());
            w.edit(t, json!({"3": {"mira": {"1": "a blue coat"}}}))?;
            w.end(&job, &answer);
            assert_eq!(w.values(t), json!({"3": {"mira": want, "You": {}}}));
            Ok(())
        });
    }
}

#[test]
fn a_set_that_was_emptied_stays_empty() {
    with(|w| {
        let t = w.on("outfit");
        w.update(wears(json!("a red dress")));
        w.edit(t, json!({"3": null}))?;
        w.say("Nobody is here.");
        w.update(json!({}));
        assert_eq!(w.values(t), json!({}));
        Ok(())
    });
}

#[test]
fn an_edit_during_the_first_update_wins_and_the_names_are_still_filled_in() {
    with(|w| {
        let t = w.on("outfit");
        let job = w.queue(w.plan(None, false).unwrap());
        w.edit(t, json!({"3": {"Mira": {"1": "a blue coat"}}}))?;
        w.end(&job, &wears(json!("a red dress")));
        assert_eq!(
            w.values(t),
            json!({"3": {"Mira": {"1": "a blue coat"}, "You": {}}})
        );
        Ok(())
    });
}

#[test]
fn an_update_queued_before_names_were_filled_in_is_read_as_it_was() {
    with(|w| {
        let t = w.on("outfit");
        let job = w.queue(w.plan(None, false).unwrap());
        w.c.execute(
            "UPDATE generations SET detail = json_remove(detail, '$.cast') WHERE id = ?1",
            [job.id],
        )?;
        let done = w.end(&job, &wears(json!("a red dress")));
        assert_eq!(done.status, "done");
        assert_eq!(w.values(t), json!({"3": {"Mira": {"1": "a red dress"}}}));
        Ok(())
    });
}

/// What an update that is asked for again would start from.
fn again(w: &W<'_>) -> Value {
    json!(w.plan(None, true).unwrap().trackers[0].values)
}

fn stats(characters: Value) -> Value {
    json!({"stats": {"Characters": characters}})
}

#[test]
fn a_first_message_read_again_starts_from_the_edit_alone_every_time() {
    with(|w| {
        // Ids: 1 to 4 are the fields for each, 5 is the set.
        let t = w.on("stats");
        w.update(health(90));
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        for _ in 0..3 {
            assert_eq!(
                again(w),
                json!({"5": {"Ash": {"1": 7}, "Mira": {}, "You": {}}})
            );
            w.end(&w.queue(w.plan(None, true).unwrap()), &health(90));
            let now = json!({"5": {"Ash": {"1": 7}, "Mira": {"1": 90}, "You": {}}});
            assert_eq!(w.values(t), now);
        }
        Ok(())
    });
}

#[test]
fn an_edit_before_the_first_update_is_all_that_reading_again_starts_from() {
    with(|w| {
        let t = w.on("stats");
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        w.update(health(90));
        assert_eq!(again(w), json!({"5": {"Ash": {"1": 7}, "Mira": {}}}));
        Ok(())
    });
}

#[test]
fn what_the_model_adds_to_a_character_made_by_hand_is_not_counted_twice() {
    with(|w| {
        let t = w.on("stats");
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        w.update(stats(json!({"Ash": {"Mood": "calm"}})));
        assert_eq!(w.values(t)["5"]["Ash"], json!({"1": 7, "3": "calm"}));
        assert_eq!(again(w), json!({"5": {"Ash": {"1": 7}}}));
        Ok(())
    });
}

#[test]
fn a_first_message_read_again_forgets_the_others_when_one_was_taken_out() {
    with(|w| {
        let t = w.on("stats");
        w.update(stats(json!({"Mira": {"Health": 90}, "Bo": {"Health": 1}})));
        w.edit(t, json!({"5": {"Bo": null}}))?;
        assert_eq!(again(w), json!({"5": {"Mira": {}, "You": {}}}));
        Ok(())
    });
}

#[test]
fn a_first_message_read_again_keeps_only_the_value_that_was_changed() {
    with(|w| {
        let t = w.on("stats");
        w.update(stats(json!({"Mira": {"Health": 90, "Mood": "calm"}})));
        w.edit(t, json!({"5": {"Mira": {"1": 50}}}))?;
        assert_eq!(again(w), json!({"5": {"Mira": {"1": 50}, "You": {}}}));
        Ok(())
    });
}

#[test]
fn a_character_new_in_a_message_is_not_counted_twice_either() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(100));
        w.say("Bo walks in and sits down.");
        w.update(stats(json!({"Bo": {"Health": 80, "Mood": "calm"}})));
        w.edit(t, json!({"5": {"Bo": {"1": 50}}}))?;
        let from = json!({"5": {"Bo": {"1": 50}, "Mira": {"1": 100}, "You": {}}});
        assert_eq!(again(w), from);
        Ok(())
    });
}

#[test]
fn an_edit_while_a_first_message_is_read_again_leaves_the_new_answer() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(90));
        let job = w.queue(w.plan(None, true).unwrap());
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        w.end(&job, &health(85));
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 85}));
        assert_eq!(w.values(t)["5"]["Ash"], json!({"1": 7}));
        assert_eq!(
            again(w),
            json!({"5": {"Ash": {"1": 7}, "Mira": {}, "You": {}}})
        );
        Ok(())
    });
}

#[test]
fn a_name_added_by_hand_stays_when_the_next_answer_leaves_it_out() {
    with(|w| {
        let t = w.on("stats");
        w.edit(t, json!({"5": {"Ash": {}}}))?;
        w.update(stats(json!({"Ash": {"Health": 50}})));
        assert_eq!(again(w), json!({"5": {"Ash": {}}}));
        w.end(&w.queue(w.plan(None, true).unwrap()), &health(9));
        assert_eq!(w.values(t), json!({"5": {"Ash": {}, "Mira": {"1": 9}}}));
        Ok(())
    });
}

#[test]
fn the_names_in_the_chat_stay_beside_an_edit_when_an_answer_changes_nothing() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(90));
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        w.end(&w.queue(w.plan(None, true).unwrap()), &json!({}));
        let now = json!({"5": {"Ash": {"1": 7}, "Mira": {}, "You": {}}});
        assert_eq!(w.values(t), now);
        Ok(())
    });
}

/// Mira had 100 health and was calm, and the newest message was read.
/// Returns the tracker and that message.
fn read_to_mira_leaving(w: &W<'_>) -> (i64, i64) {
    let t = w.on("stats");
    w.update(stats(json!({"Mira": {"Health": 100, "Mood": "calm"}})));
    let m = w.say("Mira leaves.");
    w.update(json!({}));
    (t, m)
}

/// Reads the newest message again with this answer.
fn read_again(w: &W<'_>, characters: Value) {
    w.end(&w.queue(w.plan(None, true).unwrap()), &stats(characters));
}

#[test]
fn a_character_the_model_dropped_is_not_taken_out_by_hand() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        for _ in 0..3 {
            read_again(w, json!({"Mira": null}));
            assert_eq!(w.values(t), json!({"5": {"You": {}}}), "not listed");
            let from = json!({"5": {"Mira": {"1": 100}, "You": {}}});
            assert_eq!(again(w), from);
        }
        Ok(())
    });
}

#[test]
fn a_dropped_character_keeps_the_value_a_person_changed() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"1": 50}}}))?;
        read_again(w, json!({"Mira": null, "You": null}));
        assert_eq!(w.values(t), json!({}));
        let from = json!({"5": {"Mira": {"1": 50, "3": "calm"}, "You": {}}});
        assert_eq!(again(w), from);
        Ok(())
    });
}

#[test]
fn a_character_added_by_hand_that_the_model_dropped_is_still_added() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        for _ in 0..2 {
            read_again(w, json!({"Ash": null}));
            assert_eq!(w.values(t)["5"]["Ash"], Value::Null);
            assert_eq!(again(w)["5"]["Ash"], json!({"1": 7}));
        }
        Ok(())
    });
}

#[test]
fn a_character_dropped_before_any_update_read_the_edit_is_still_there() {
    with(|w| {
        let t = w.on("stats");
        w.update(stats(json!({"Mira": {"Health": 100, "Mood": "calm"}})));
        w.say("Mira leaves.");
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        w.update(stats(json!({"Mira": null})));
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 100}));
        Ok(())
    });
}

#[test]
fn a_dropped_character_that_the_next_answer_names_is_listed_again() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        read_again(w, json!({"Mira": null}));
        read_again(w, json!({"Mira": {"Health": 90}}));
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 90}));
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 100}));
        Ok(())
    });
}

#[test]
fn a_character_taken_out_by_hand_stays_out_when_the_model_drops_it_too() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        let job = w.queue(w.plan(None, true).unwrap());
        w.edit(t, json!({"5": {"Mira": null}}))?;
        w.end(&job, &stats(json!({"Mira": null})));
        assert_eq!(again(w), json!({"5": {"You": {}}}), "while it ran");
        read_again(w, json!({}));
        assert_eq!(again(w), json!({"5": {"You": {}}}), "before it ran");
        Ok(())
    });
}

#[test]
fn a_dropped_character_added_again_by_hand_has_the_new_values() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"1": 50, "3": null}}}))?;
        read_again(w, json!({"Mira": null}));
        w.edit(t, json!({"5": {"mira": {"1": 7}}}))?;
        assert_eq!(again(w)["5"]["mira"], json!({"1": 7}));
        w.edit(t, json!({"5": {"mira": null}}))?;
        assert_eq!(again(w), json!({"5": {"You": {}}}), "and taken out again");
        Ok(())
    });
}

#[test]
fn a_name_only_the_model_found_goes_when_an_answer_drops_it() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        read_again(w, json!({"Kay": {"Health": 3}}));
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        assert_eq!(again(w)["5"]["Kay"], json!({}));
        read_again(w, json!({"Kay": null}));
        assert_eq!(again(w)["5"]["Kay"], Value::Null);
        assert_eq!(again(w)["5"]["Ash"], json!({"1": 7}));
        Ok(())
    });
}

#[test]
fn a_dropped_character_comes_along_with_a_removed_reply_and_a_copy() {
    with(|w| {
        let (t, m) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        read_again(w, json!({"Mira": null}));
        let from = json!({"5": {"Mira": {"1": 100}, "You": {}}});

        let copy = conv::duplicate(w.c, w.user, w.chat, None)?.chat_id;
        let plan = trackers::plan(w.c, w.user, copy, None, true, None)?.unwrap();
        assert_eq!(json!(plan.trackers[0].values), from, "in a copy");

        w.other_reply(m, "Mira stays.");
        let gone = conv::delete_swipe(w.c, w.user, m, 0, w.rev(m))?.removed;
        w.queue_free_restore(m, &gone)?;
        w.show(m, 0);
        assert_eq!(again(w), from, "put back");
        Ok(())
    });
}

#[test]
fn only_the_character_taken_out_by_hand_stays_out_when_the_model_drops_the_rest() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": null}}))?;
        for _ in 0..2 {
            read_again(w, json!({"You": null}));
            assert_eq!(w.values(t), json!({}));
            assert_eq!(again(w), json!({"5": {"You": {}}}));
        }
        Ok(())
    });
}

#[test]
fn a_value_left_blank_in_a_character_added_again_stays_blank() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"3": "sad"}}}))?;
        read_again(w, json!({"Mira": null}));
        w.edit(t, json!({"5": {"Mira": {"1": 7}}}))?;
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 7}));
        read_again(w, json!({}));
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 7}), "as listed");

        // Taken out in between, and only the name.
        read_again(w, json!({"Mira": null}));
        w.edit(t, json!({"5": {"Mira": {"1": 8}}}))?;
        w.edit(t, json!({"5": {"Mira": null}}))?;
        w.edit(t, json!({"5": {"Mira": {}}}))?;
        assert_eq!(again(w)["5"]["Mira"], json!({}));
        Ok(())
    });
}

#[test]
fn a_value_left_blank_stays_blank_when_nobody_changed_the_character_before() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        read_again(w, json!({"Mira": null}));
        w.edit(t, json!({"5": {"Mira": {"1": 7}}}))?;
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 7}));
        Ok(())
    });
}

#[test]
fn a_dropped_character_added_again_while_an_update_runs_has_only_the_new_values() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"1": 50}}}))?;
        read_again(w, json!({"Mira": null}));
        let job = w.queue(w.plan(None, true).unwrap());
        w.edit(t, json!({"5": {"Mira": {"1": 7}}}))?;
        w.end(&job, &json!({}));
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 7}));
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 7}));
        Ok(())
    });
}

#[test]
fn a_dropped_character_that_the_state_before_loses_keeps_only_what_a_person_changed() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(100));
        let m = w.say("Bo walks in.");
        w.update(stats(json!({"Bo": {"Health": 100, "Mood": "calm"}})));
        w.say("Bo leaves.");
        w.update(json!({}));
        w.edit(t, json!({"5": {"Bo": {"3": "sad"}}}))?;
        read_again(w, json!({"Bo": null}));
        assert_eq!(again(w)["5"]["Bo"], json!({"1": 100, "3": "sad"}));
        w.c.execute("DELETE FROM tracker_states WHERE message_id = ?1", [m])?;
        assert_eq!(again(w)["5"]["Bo"], json!({"3": "sad"}));
        Ok(())
    });
}

#[test]
fn a_name_that_went_in_and_out_never_makes_a_state_too_long_to_copy() {
    with(|w| {
        let (t, m) = read_to_mira_leaving(w);
        let most = rt_core::tracker::MAX_STATE;
        let state = |mood: String| json!({"5": {"Mira": {"3": mood}}}).to_string();
        let full = state("x".repeat(most - state(String::new()).len()));
        w.c.execute(
            "UPDATE tracker_states SET value = ?2 WHERE message_id = ?1",
            params![m, full],
        )?;
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        w.edit(t, json!({"5": {"Ash": null}}))?;
        let long: i64 = w.c.query_row(
            "SELECT octet_length(value) FROM tracker_states WHERE message_id = ?1",
            [m],
            |r| r.get(0),
        )?;
        assert!(long <= most as i64, "{long}");
        Ok(())
    });
}

/// Mira had 100 health and was calm before the newest message, which was read
/// as 90, and then a person wrote 50. Returns the tracker.
fn read_and_set_to_50(w: &W<'_>) -> i64 {
    let t = w.on("stats");
    w.update(stats(json!({"Mira": {"Health": 100, "Mood": "calm"}})));
    w.say("Mira loses 10.");
    w.update(health(90));
    w.edit(t, json!({"5": {"Mira": {"1": 50}}})).unwrap();
    t
}

#[test]
fn a_number_changed_by_hand_is_where_every_reading_again_starts() {
    with(|w| {
        let t = read_and_set_to_50(w);
        for answer in [40, 30, 20] {
            assert_eq!(again(w)["5"]["Mira"], json!({"1": 50, "3": "calm"}));
            read_again(w, json!({"Mira": {"Health": answer}}));
            assert_eq!(w.values(t)["5"]["Mira"]["1"], answer, "the answer shows");
        }
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 50, "3": "calm"}));
        Ok(())
    });
}

#[test]
fn an_answer_with_the_number_from_before_the_message_leaves_the_start_alone() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 100}}));
        assert_eq!(w.values(t)["5"]["Mira"]["1"], 100);
        assert_eq!(again(w)["5"]["Mira"]["1"], 50);
        Ok(())
    });
}

#[test]
fn a_value_emptied_by_hand_is_empty_again_when_the_model_filled_it_in() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        read_again(w, json!({"Mira": {"Mood": "sad"}}));
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 100, "3": "sad"}));
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 100}));
        Ok(())
    });
}

#[test]
fn a_character_added_by_hand_starts_with_the_number_it_was_given() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        for answer in [6, 5] {
            read_again(w, json!({"Ash": {"Health": answer, "Mood": "sad"}}));
            let now = json!({"1": answer, "3": "sad"});
            assert_eq!(w.values(t)["5"]["Ash"], now);
            assert_eq!(again(w)["5"]["Ash"], json!({"1": 7}));
        }
        Ok(())
    });
}

#[test]
fn a_character_taken_out_by_hand_is_out_again_when_the_model_listed_it() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": null}}))?;
        for answer in [40, 30] {
            read_again(w, json!({"Mira": {"Health": answer}}));
            assert_eq!(w.values(t)["5"]["Mira"], json!({"1": answer}));
            assert_eq!(again(w), json!({"5": {"You": {}}}));
        }
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        let others = json!({"5": {"Ash": {"1": 7}, "You": {}}});
        assert_eq!(again(w), others, "beside another change");
        // What a person then changes of it is theirs, and no more than that.
        w.edit(t, json!({"5": {"Mira": {"3": "sad"}}}))?;
        assert_eq!(again(w)["5"]["Mira"], json!({"3": "sad"}));
        Ok(())
    });
}

#[test]
fn a_number_written_before_any_update_read_the_message_is_kept_as_the_start() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(100));
        w.say("Mira loses 10.");
        w.edit(t, json!({"5": {"Mira": {"1": 50}}}))?;
        w.update(health(40));
        assert_eq!(w.values(t)["5"]["Mira"]["1"], 40);
        assert_eq!(again(w)["5"]["Mira"]["1"], 50);
        Ok(())
    });
}

#[test]
fn a_number_changed_by_hand_after_the_answer_is_the_new_start() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40}}));
        w.edit(t, json!({"5": {"Mira": {"3": "sad"}}}))?;
        let other = json!({"1": 50, "3": "sad"});
        assert_eq!(again(w)["5"]["Mira"], other, "another value");
        w.edit(t, json!({"5": {"Mira": {"1": 45}}}))?;
        assert_eq!(again(w)["5"]["Mira"]["1"], 45);
        read_again(w, json!({"Mira": {"Health": 35}}));
        assert_eq!(again(w)["5"]["Mira"]["1"], 45, "and stays it");
        Ok(())
    });
}

#[test]
fn a_number_changed_by_hand_while_the_message_is_read_again_is_the_new_start() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40}}));
        let job = w.queue(w.plan(None, true).unwrap());
        w.edit(t, json!({"5": {"Mira": {"1": 45}}}))?;
        w.end(&job, &health(30));
        assert_eq!(w.values(t)["5"]["Mira"]["1"], 45, "the edit wins");
        assert_eq!(again(w)["5"]["Mira"]["1"], 45);
        Ok(())
    });
}

#[test]
fn a_change_further_up_shows_beside_the_number_changed_by_hand() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40}}));
        let before = json!({"5": {"Mira": {"1": 80, "3": "glad"}, "You": {}}}).to_string();
        w.c.execute(
            "UPDATE tracker_states SET value = ?1
             WHERE message_id = (SELECT min(message_id) FROM tracker_states)",
            [before],
        )?;
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 50, "3": "glad"}));
        assert_eq!(w.values(t)["5"]["Mira"]["1"], 40);
        Ok(())
    });
}

#[test]
fn a_character_taken_out_and_added_again_after_an_answer_has_only_the_new_values() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40}}));
        w.edit(t, json!({"5": {"Mira": null}}))?;
        assert_eq!(again(w), json!({"5": {"You": {}}}));
        w.edit(t, json!({"5": {"Mira": {"1": 7}}}))?;
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 7}));
        // Without a health, neither the 100 nor the 50 is back.
        w.edit(t, json!({"5": {"Mira": null}}))?;
        w.edit(t, json!({"5": {"Mira": {"3": "sad"}}}))?;
        assert_eq!(again(w)["5"]["Mira"], json!({"3": "sad"}));
        // The same for one that the state before does not have.
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        read_again(w, json!({"Ash": {"Health": 6}}));
        w.edit(t, json!({"5": {"Ash": null}}))?;
        w.edit(t, json!({"5": {"Ash": {"3": "sad"}}}))?;
        assert_eq!(again(w)["5"]["Ash"], json!({"3": "sad"}));
        Ok(())
    });
}

#[test]
fn a_number_changed_by_hand_comes_along_with_a_removed_reply_and_a_copy() {
    with(|w| {
        read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40}}));

        let copy = conv::duplicate(w.c, w.user, w.chat, None)?.chat_id;
        let plan = trackers::plan(w.c, w.user, copy, None, true, None)?.unwrap();
        let there = json!(plan.trackers[0].values);
        assert_eq!(there["5"]["Mira"]["1"], 50, "in a copy");

        let m = plan_message(w);
        w.other_reply(m, "Mira loses nothing.");
        let gone = conv::delete_swipe(w.c, w.user, m, 0, w.rev(m))?.removed;
        w.queue_free_restore(m, &gone)?;
        w.show(m, 0);
        assert_eq!(again(w)["5"]["Mira"]["1"], 50, "put back");
        Ok(())
    });
}

fn plan_message(w: &W<'_>) -> i64 {
    w.plan(None, true).unwrap().message_id
}

#[test]
fn a_file_still_tells_what_a_person_changed_after_the_answer_changed_it_too() {
    with(|w| {
        let t = read_and_set_to_50(w);
        w.edit(t, json!({"5": {"Ash": {"1": 7}}}))?;
        read_again(
            w,
            json!({"Mira": {"Health": 40}, "Ash": {"Health": 6, "Mood": "sad"}}),
        );
        let file = trackers::export(w.c, w.user, w.chat)?;
        let last = file.states.last().unwrap();
        let now = &last.values["stats"]["Characters"];
        assert_eq!(now["Mira"]["Health"], 40);
        let read = &last.changed["stats"]["Characters"];
        assert_eq!(read["Mira"]["Health"], 100);
        assert_eq!(read["Mira"]["Mood"], "calm");
        assert_eq!(read["Ash"]["Health"], Value::Null);
        assert_eq!(read["Ash"]["Mood"], "sad");
        // One that is not listed any more is not named as taken out by hand.
        read_again(w, json!({"Mira": null}));
        let file = trackers::export(w.c, w.user, w.chat)?;
        let last = file.states.last().unwrap();
        let read = &last.changed["stats"]["Characters"];
        assert_eq!(read.get("Mira"), None);
        Ok(())
    });
}

#[test]
fn everybody_taken_out_by_hand_stays_out_when_the_model_lists_somebody_new() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": null, "You": null}}))?;
        for answer in [3, 2] {
            read_again(w, json!({"Bo": {"Health": answer}}));
            assert_eq!(w.values(t), json!({"5": {"Bo": {"1": answer}}}));
            let set = again(w)["5"].clone();
            assert_eq!(set.get("Mira"), None);
            assert_eq!(set.get("You"), None);
        }
        Ok(())
    });
}

/// Reads the newest message again, and a person makes this change before the
/// answer comes.
fn edit_while_read_again(w: &W<'_>, tracker: i64, change: Value, answer: Value) {
    let job = w.queue(w.plan(None, true).unwrap());
    w.edit(tracker, json!({ "5": change })).unwrap();
    w.end(&job, &stats(answer));
}

#[test]
fn a_number_typed_back_while_the_message_is_read_again_stays() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40}}));
        let answer = json!({"Mira": {"Health": 30}, "Bo": {"Health": 5}});
        edit_while_read_again(w, t, json!({"Mira": {"1": 50}}), answer);
        assert_eq!(w.values(t)["5"]["Mira"]["1"], 50);
        assert_eq!(w.values(t)["5"]["Bo"]["1"], 5, "the rest of the answer");
        assert_eq!(again(w)["5"]["Mira"]["1"], 50);
        Ok(())
    });
}

#[test]
fn a_number_typed_back_stays_when_the_answer_drops_the_character() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40, "Mood": "sad"}}));
        let change = json!({"Mira": {"1": 50}});
        edit_while_read_again(w, t, change, json!({"Mira": null}));
        // The mood was of the last answer.
        let now = json!({"1": 50, "3": "calm"});
        assert_eq!(w.values(t)["5"]["Mira"], now);
        assert_eq!(again(w)["5"]["Mira"], now);
        Ok(())
    });
}

#[test]
fn a_character_taken_out_once_more_while_the_message_is_read_again_stays_out() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": null}}))?;
        read_again(w, json!({"Mira": {"Health": 40}}));
        let answer = json!({"Mira": {"Health": 30}});
        edit_while_read_again(w, t, json!({"Mira": null}), answer);
        assert_eq!(w.values(t), json!({"5": {"You": {}}}));
        assert_eq!(again(w), json!({"5": {"You": {}}}));
        Ok(())
    });
}

#[test]
fn a_value_emptied_once_more_while_the_message_is_read_again_stays_empty() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": {"3": null}}}))?;
        read_again(w, json!({"Mira": {"Mood": "sad"}}));
        let answer = json!({"Mira": {"Mood": "angry"}});
        edit_while_read_again(w, t, json!({"Mira": {"3": null}}), answer);
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 100}));
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 100}));
        Ok(())
    });
}

#[test]
fn the_number_from_before_the_message_typed_while_it_is_read_again_stays() {
    with(|w| {
        let t = w.on("stats");
        w.update(health(100));
        w.say("Mira loses 10.");
        w.update(health(90));
        let answer = json!({"Mira": {"Health": 80}});
        edit_while_read_again(w, t, json!({"Mira": {"1": 100}}), answer);
        assert_eq!(w.values(t)["5"]["Mira"]["1"], 100);
        assert_eq!(again(w)["5"]["Mira"]["1"], 100);
        Ok(())
    });
}

#[test]
fn a_dropped_character_added_again_as_it_was_while_an_update_runs_stays() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": null}));
        let mira = json!({"1": 50, "3": "calm"});
        let change = json!({ "Mira": mira });
        edit_while_read_again(w, t, change, json!({"Mira": null}));
        assert_eq!(w.values(t)["5"]["Mira"], mira);
        assert_eq!(again(w)["5"]["Mira"], mira);
        Ok(())
    });
}

#[test]
fn the_number_of_the_last_answer_typed_while_the_message_is_read_again_stays() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": {"Health": 40}}));
        w.edit(t, json!({"5": {"Mira": {"1": 45}}}))?;
        let answer = json!({"Mira": {"Health": 30}});
        edit_while_read_again(w, t, json!({"Mira": {"1": 40}}), answer);
        assert_eq!(w.values(t)["5"]["Mira"]["1"], 40);
        assert_eq!(again(w)["5"]["Mira"]["1"], 40);
        Ok(())
    });
}

#[test]
fn a_dropped_character_added_again_with_only_a_number_while_an_update_runs_keeps_it() {
    with(|w| {
        let t = read_and_set_to_50(w);
        read_again(w, json!({"Mira": null}));
        let answer = json!({"Mira": {"Health": 30}});
        edit_while_read_again(w, t, json!({"Mira": {"1": 50}}), answer);
        // The mood was left blank.
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 50}));
        assert_eq!(again(w)["5"]["Mira"], json!({"1": 50}));
        Ok(())
    });
}

#[test]
fn a_number_emptied_in_a_character_the_model_listed_again_stays_empty() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": null}}))?;
        read_again(w, json!({"Mira": {"Health": 40}}));
        let answer = json!({"Mira": {"Health": 30, "Mood": "sad"}});
        edit_while_read_again(w, t, json!({"Mira": {"1": null}}), answer);
        // The mood is of the answer: nobody changed it.
        assert_eq!(w.values(t)["5"]["Mira"], json!({"3": "sad"}));
        Ok(())
    });
}

#[test]
fn a_character_the_model_listed_again_follows_the_answer_beside_another_edit() {
    with(|w| {
        let (t, _) = read_to_mira_leaving(w);
        w.edit(t, json!({"5": {"Mira": null}}))?;
        read_again(w, json!({"Mira": {"Health": 40}}));
        let answer = json!({"Mira": {"Health": 30}});
        edit_while_read_again(w, t, json!({"Ash": {"1": 7}}), answer);
        assert_eq!(w.values(t)["5"]["Mira"], json!({"1": 30}));
        assert_eq!(w.values(t)["5"]["Ash"], json!({"1": 7}));
        Ok(())
    });
}
