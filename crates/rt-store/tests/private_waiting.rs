// SPDX-License-Identifier: AGPL-3.0-or-later

//! A message is made private after a reply that is not finished got its
//! words (#1252). That reply is then not for those who did not hear it. The
//! same goes for a prompt that is still being edited when that happens (#1263),
//! and for words that came from a memory (#1250).

use rt_core::group::GroupGreeting;
use rt_store::chats::AuthorKind;
use rt_store::connections::{self, NewConnection};
use rt_store::conversation as conv;
use rt_store::generations::{self as gens, Answer, Enqueue, GenKind, GenView, NewStep, StepState};
use rt_store::groups;
use rt_store::hearing::{self, PromptHeard};
use rt_store::memory::{self, Range};
use rt_store::rusqlite::Transaction;
use rt_store::users::{self, Role};
use rt_store::{Durability, Result, Store};
use serde_json::{Map, Value, json};

/// A group of three in which everybody heard the secret.
struct Told<'a> {
    tx: &'a Transaction<'a>,
    user: i64,
    chat: i64,
    connection: i64,
    mira: i64,
    bo: i64,
    cleo: i64,
    secret: i64,
}

impl<'a> Told<'a> {
    fn new(tx: &'a Transaction<'a>) -> Result<Told<'a>> {
        let user = users::create(tx, "ann", None, Role::User)?.unwrap().id;
        let new = NewConnection {
            name: "Test",
            kind: "koboldcpp",
            base_url: "http://127.0.0.1:5001",
            caps: &json!({}),
        };
        let connection = connections::create(tx, user, &new)?.id;
        let mut who = Vec::new();
        for name in ["Mira", "Bo", "Cleo"] {
            let fields = Map::from_iter([("name".to_string(), json!(name))]);
            who.push(rt_store::library::create_blank(tx, user, fields)?.0);
        }
        let chat = groups::create_group_chat(tx, user, &who, None, &GroupGreeting::default())?;
        let mut told = Told {
            tx,
            user,
            chat: chat.chat_id,
            connection,
            mira: who[0],
            bo: who[1],
            cleo: who[2],
            secret: 0,
        };
        told.secret = told.say("The locket opens the crypt.", None, &[])?;
        Ok(told)
    }

    fn say(&self, text: &str, by: Option<i64>, heard_by: &[i64]) -> Result<i64> {
        self.say_in(self.chat, text, by, heard_by)
    }

    /// A message for everybody in another group with the same members.
    fn elsewhere(&self) -> Result<memory::Told> {
        let who = [self.mira, self.bo, self.cleo];
        let none = GroupGreeting::default();
        let chat_id = groups::create_group_chat(self.tx, self.user, &who, None, &none)?.chat_id;
        let id = self.say_in(chat_id, "The bell is cracked.", None, &[])?;
        Ok(memory::Told {
            chat_id,
            range: Range {
                first: id,
                last: id,
            },
            source: false,
        })
    }

    fn say_in(&self, chat: i64, text: &str, by: Option<i64>, heard_by: &[i64]) -> Result<i64> {
        let turn = conv::NewTurn {
            author: by.map_or(AuthorKind::User, |_| AuthorKind::Character),
            author_id: by,
            author_name: by.map_or("Ann", |_| "Bo"),
            text,
            images: &[],
            parent_id: None,
            heard_by,
            extra: None,
        };
        Ok(conv::append(self.tx, self.user, chat, &turn)?.message.id)
    }

    fn queue(&self, kind: GenKind, target: Option<i64>, prompt: Option<&str>) -> Result<GenView> {
        let mut request = json!({});
        if let Some(p) = prompt {
            request["prompt"] = json!(p);
        }
        let job = Enqueue {
            chat_id: Some(self.chat),
            kind,
            target,
            connection_id: self.connection,
            request,
            priority: 0,
            revise: None,
            owner: gens::OWNER_CHAT.into(),
            label: String::new(),
            detail: Value::Null,
        };
        gens::enqueue(self.tx, self.user, &job)
    }

    /// Bo's next reply, from a prompt the user edited.
    fn edited(&self) -> Result<GenView> {
        let prompt = "Ann: The locket opens the crypt.\nBo:";
        self.queue(GenKind::New, Some(self.bo), Some(prompt))
    }

    /// Bo's next reply, which has asked the user about a tool.
    fn asking(&self) -> Result<(GenView, i64)> {
        let g = self.queue(GenKind::New, Some(self.bo), None)?;
        assert!(gens::start(self.tx, g.id, None, None)?);
        let call = NewStep {
            call_id: "call-1".into(),
            tool: "roll_dice".into(),
            label: "Roll dice".into(),
            arguments: "{}".into(),
            signature: None,
            state: StepState::Asking,
            result: None,
            question: None,
        };
        let g = gens::add_steps(self.tx, g.id, "To the crypt!", "", &[call])?.unwrap();
        assert_eq!(g.status, "waiting");
        let step = gens::steps(self.tx, g.id)?[0].id;
        Ok((g, step))
    }

    /// What goes along with Bo's prompt when the user opens it to edit it.
    fn opened(&self) -> Result<PromptHeard> {
        PromptHeard::now(self.tx, self.chat, vec![self.bo])
    }

    /// The user sends the prompt they opened and edited.
    fn send(&self, heard: &PromptHeard) -> Result<GenView> {
        let g = self.edited()?;
        hearing::keep_to_heard(self.tx, self.user, self.chat, g.message_id.unwrap(), heard)?;
        Ok(g)
    }

    fn hears(&self, message: i64, who: &[i64]) -> Result<()> {
        let rev = conv::message(self.tx, self.user, message)?.rev;
        let edit = conv::Edit {
            heard_by: Some(who.to_vec()),
            ..conv::Edit::default()
        };
        conv::edit(self.tx, self.user, message, rev, &edit).map(drop)
    }

    fn heard_by(&self, g: &GenView) -> Result<Vec<i64>> {
        Ok(conv::message(self.tx, self.user, g.message_id.unwrap())?.heard_by)
    }
}

async fn given(check: impl FnOnce(&Told<'_>) -> Result<()> + Send + 'static) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store
        .write(Durability::Full, move |tx| check(&Told::new(tx)?))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_reply_with_an_edited_prompt_follows_a_message_made_private() {
    given(|t| {
        let g = t.edited()?;
        let rev = conv::message(t.tx, t.user, g.message_id.unwrap())?.rev;
        t.hears(t.secret, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        let now = conv::message(t.tx, t.user, g.message_id.unwrap())?.rev;
        assert!(now > rev, "an edit from before is refused");
        // Starting it changes nothing more.
        assert!(gens::start(t.tx, g.id, None, None)?);
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_reply_that_asks_follows_a_message_made_private() {
    given(|t| {
        let (g, step) = t.asking()?;
        t.hears(t.secret, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        gens::answer_step(t.tx, t.user, step, &Answer::Allow)?;
        assert!(gens::start(t.tx, g.id, None, None)?);
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn an_answered_reply_back_in_the_queue_follows_a_message_made_private() {
    given(|t| {
        let (g, step) = t.asking()?;
        let g2 = gens::answer_step(t.tx, t.user, step, &Answer::Allow)?;
        assert_eq!(g2.status, "queued");
        t.hears(t.secret, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

/// It can still ask about a tool and wait, with the words in its text.
#[tokio::test]
async fn a_reply_being_written_follows_a_message_made_private() {
    given(|t| {
        let g = t.queue(GenKind::New, Some(t.bo), None)?;
        assert!(gens::start(t.tx, g.id, None, None)?);
        t.hears(t.secret, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

/// The words are in the prompt, however long ago they were said.
#[tokio::test]
async fn a_message_from_before_the_speakers_last_reply_counts() {
    given(|t| {
        t.say("It rains.", Some(t.bo), &[])?;
        let g = t.edited()?;
        t.hears(t.secret, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn two_messages_made_private_leave_those_who_heard_both() {
    given(|t| {
        let other = t.say("The bell is cracked.", None, &[])?;
        let (g, _) = t.asking()?;
        t.hears(t.secret, &[t.mira, t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo, t.cleo]);
        t.hears(other, &[t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.bo, t.cleo]);
        // Telling everybody after all does not open what Bo writes.
        t.hears(other, &[])?;
        assert_eq!(t.heard_by(&g)?, [t.bo, t.cleo]);
        Ok(())
    })
    .await;
}

/// The first change takes Bo off the list, and Bo has the words all the same.
#[tokio::test]
async fn a_second_change_to_the_same_message_counts_too() {
    given(|t| {
        let (g, _) = t.asking()?;
        t.hears(t.secret, &[t.mira, t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo, t.cleo]);
        t.hears(t.secret, &[t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.bo, t.cleo]);
        // The wrong pick, put right.
        t.hears(t.secret, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.bo]);
        Ok(())
    })
    .await;
}

/// The text has no character as its author, so nobody has to stay on its list.
#[tokio::test]
async fn a_continued_message_of_the_user_follows_too() {
    given(|t| {
        let last = t.say("And then", None, &[])?;
        let prompt = Some("Ann: The locket opens the crypt.\nAnn: And then");
        let g = t.queue(GenKind::Continue, Some(last), prompt)?;
        t.hears(t.secret, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira]);
        // Nobody heard both now. An empty list would be everybody.
        t.hears(t.secret, &[t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.mira]);
        Ok(())
    })
    .await;
}

/// Its prompt is built when it starts, without the words.
#[tokio::test]
async fn a_reply_that_has_no_prompt_yet_stays_for_everybody() {
    given(|t| {
        let g = t.queue(GenKind::New, Some(t.bo), None)?;
        t.hears(t.secret, &[t.mira])?;
        assert!(t.heard_by(&g)?.is_empty());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_message_the_speaker_never_heard_changes_nothing() {
    given(|t| {
        let whisper = t.say("The bell is cracked.", None, &[t.mira, t.cleo])?;
        let g = t.edited()?;
        t.hears(whisper, &[t.mira])?;
        assert!(t.heard_by(&g)?.is_empty());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn telling_one_more_member_changes_nothing() {
    given(|t| {
        let whisper = t.say("The bell is cracked.", None, &[t.bo])?;
        t.say("It rains.", Some(t.bo), &[])?;
        let g = t.edited()?;
        assert!(t.heard_by(&g)?.is_empty());
        t.hears(whisper, &[t.bo, t.mira])?;
        assert!(t.heard_by(&g)?.is_empty());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_message_after_the_reply_and_a_finished_reply_change_nothing() {
    given(|t| {
        let reply = t.say("It rains.", Some(t.bo), &[])?;
        let later = t.say("The bell is cracked.", None, &[])?;
        let g = t.queue(GenKind::Swipe, Some(reply), Some("Ann: Hi\nBo:"))?;
        t.hears(later, &[t.mira])?;
        assert!(t.heard_by(&g)?.is_empty());
        gens::start(t.tx, g.id, None, None)?;
        gens::finish(t.tx, g.id, gens::End::Done, "Aye.", None)?;
        t.hears(t.secret, &[t.mira])?;
        assert!(t.heard_by(&g)?.is_empty());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_prompt_opened_before_a_message_was_made_private_keeps_the_reply_private() {
    given(|t| {
        // However long ago it was said: the words are in the prompt.
        t.say("It rains.", Some(t.bo), &[])?;
        let heard = t.opened()?;
        t.hears(t.secret, &[t.mira])?;
        let g = t.send(&heard)?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        // One more change while it waits still counts.
        t.hears(t.secret, &[t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.bo]);
        assert!(gens::start(t.tx, g.id, None, None)?);
        assert_eq!(t.heard_by(&g)?, [t.bo]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_private_message_heard_by_fewer_while_the_prompt_is_open_counts() {
    given(|t| {
        let whisper = t.say("The bell is cracked.", None, &[t.mira, t.bo, t.cleo])?;
        t.say("It rains.", Some(t.bo), &[])?;
        let heard = t.opened()?;
        t.hears(whisper, &[t.mira, t.bo])?;
        let g = t.send(&heard)?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn two_messages_changed_while_the_prompt_is_open_leave_those_who_hear_both() {
    given(|t| {
        let other = t.say("The bell is cracked.", None, &[])?;
        let heard = t.opened()?;
        t.hears(t.secret, &[t.mira])?;
        // Changed twice: only where it ends counts.
        t.hears(t.secret, &[t.mira, t.cleo])?;
        t.hears(other, &[t.cleo])?;
        let g = t.send(&heard)?;
        assert_eq!(t.heard_by(&g)?, [t.bo, t.cleo]);
        Ok(())
    })
    .await;
}

/// The model continues a text of the user, so no speaker has to stay on it.
#[tokio::test]
async fn a_message_of_the_user_continued_from_an_edited_prompt_is_never_opened() {
    given(|t| {
        let other = t.say("The bell is cracked.", None, &[])?;
        let last = t.say("And then", None, &[])?;
        let heard = PromptHeard::now(t.tx, t.chat, hearing::readers(t.tx, last)?)?;
        t.hears(t.secret, &[t.mira])?;
        t.hears(other, &[t.cleo])?;
        let prompt = Some("Ann: The locket opens the crypt.\nAnn: And then");
        let g = t.queue(GenKind::Continue, Some(last), prompt)?;
        hearing::keep_to_heard(t.tx, t.user, t.chat, last, &heard)?;
        // Nobody heard both. An empty list would be everybody.
        assert_eq!(t.heard_by(&g)?, [t.mira]);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_change_that_hides_nothing_in_the_prompt_leaves_the_reply_open() {
    given(|t| {
        let whisper = t.say("The bell is cracked.", None, &[t.mira, t.cleo])?;
        let shared = t.say("The key is bent.", None, &[t.bo])?;
        t.say("It rains.", Some(t.bo), &[])?;
        let heard = t.opened()?;
        // Bo never heard the first, and one more hears the second.
        t.hears(whisper, &[t.mira])?;
        t.hears(shared, &[t.bo, t.mira])?;
        // Made private and opened again.
        t.hears(t.secret, &[t.mira])?;
        t.hears(t.secret, &[])?;
        // Not there when the prompt was made.
        t.say("The well is dry.", None, &[t.mira])?;
        let g = t.send(&heard)?;
        assert!(t.heard_by(&g)?.is_empty());
        // The same lists as when it was opened.
        gens::cancel_queued(t.tx, g.id)?;
        let g = t.send(&t.opened()?)?;
        assert!(t.heard_by(&g)?.is_empty());
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_message_after_the_reply_that_is_written_again_changes_nothing() {
    given(|t| {
        let reply = t.say("It rains.", Some(t.bo), &[])?;
        let later = t.say("The bell is cracked.", None, &[])?;
        let heard = t.opened()?;
        t.hears(later, &[t.mira])?;
        let g = t.queue(GenKind::Swipe, Some(reply), Some("Ann: Hi\nBo:"))?;
        hearing::keep_to_heard(t.tx, t.user, t.chat, reply, &heard)?;
        assert!(t.heard_by(&g)?.is_empty());
        t.hears(t.secret, &[t.mira])?;
        hearing::keep_to_heard(t.tx, t.user, t.chat, reply, &heard)?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

/// What the client sends back for a prompt with a memory of `told`.
fn with_memory(t: &Told<'_>, told: &memory::Told) -> Result<PromptHeard> {
    let mut heard = json!(t.opened()?);
    heard["told"] = json!([told]);
    Ok(serde_json::from_value(heard).unwrap())
}

#[tokio::test]
async fn an_edited_prompt_with_a_memory_follows_a_message_of_another_chat() {
    given(|t| {
        let told = t.elsewhere()?;
        // Made private while the prompt is open.
        let heard = with_memory(t, &told)?;
        t.hears(told.range.first, &[t.mira, t.cleo])?;
        let g = t.send(&heard)?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo, t.cleo]);
        // And once more while the reply waits in the queue.
        t.hears(told.range.first, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        // Starting it does not lose the note.
        assert!(gens::start(t.tx, g.id, None, None)?);
        gens::keep_told(t.tx, g.id, &[])?;
        t.hears(told.range.first, &[t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.bo]);
        Ok(())
    })
    .await;
}

/// A take of an old reply can have a memory of what was said after it.
#[tokio::test]
async fn an_edited_prompt_with_a_memory_of_a_later_message_follows_it() {
    given(|t| {
        let reply = t.say("It rains.", Some(t.bo), &[])?;
        let later = t.say("The bell is cracked.", None, &[])?;
        let told = memory::Told {
            chat_id: t.chat,
            range: Range {
                first: later,
                last: later,
            },
            source: false,
        };
        let heard = with_memory(t, &told)?;
        t.hears(later, &[t.mira])?;
        let g = t.queue(GenKind::Swipe, Some(reply), Some("Ann: Hi\nBo:"))?;
        hearing::keep_to_heard(t.tx, t.user, t.chat, reply, &heard)?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo]);
        Ok(())
    })
    .await;
}

/// The client says what it was made from, so a wrong id must not show who
/// hears a message of somebody else.
#[tokio::test]
async fn a_message_of_another_user_is_not_looked_at() {
    given(|t| {
        let other = users::create(t.tx, "eve", None, Role::User)?.unwrap().id;
        let told = t.elsewhere()?;
        let heard = with_memory(t, &told)?;
        t.hears(told.range.first, &[t.mira])?;
        t.tx.execute(
            "UPDATE chats SET user_id = ?2 WHERE id = ?1",
            [told.chat_id, other],
        )?;
        let g = t.send(&heard)?;
        assert!(t.heard_by(&g)?.is_empty());
        Ok(())
    })
    .await;
}

/// What it wrote before the question had the memory. The prompt it goes on
/// with does not.
#[tokio::test]
async fn a_reply_that_goes_on_after_a_question_still_follows_its_first_prompt() {
    given(|t| {
        let (told, other) = (t.elsewhere()?, t.elsewhere()?);
        let (g, step) = t.asking()?;
        gens::keep_told(t.tx, g.id, &[told])?;
        gens::answer_step(t.tx, t.user, step, &Answer::Allow)?;
        assert!(gens::start(t.tx, g.id, None, None)?);
        gens::keep_told(t.tx, g.id, &[other])?;
        t.hears(told.range.first, &[t.mira, t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.mira, t.bo, t.cleo]);
        t.hears(other.range.first, &[t.cleo])?;
        assert_eq!(t.heard_by(&g)?, [t.bo, t.cleo]);
        Ok(())
    })
    .await;
}

/// Nobody in the chat of a text of the user heard it. An empty list would be
/// everybody.
#[tokio::test]
async fn a_continued_message_is_not_opened_when_no_member_heard_what_it_tells() {
    given(|t| {
        let told = t.elsewhere()?;
        t.tx.execute(
            "DELETE FROM chat_members WHERE chat_id = ?1 AND character_id = ?2",
            [t.chat, t.mira],
        )?;
        let last = t.say("And then", None, &[])?;
        let g = t.queue(GenKind::Continue, Some(last), None)?;
        assert!(gens::start(t.tx, g.id, None, None)?);
        gens::keep_told(t.tx, g.id, &[told])?;
        t.hears(told.range.first, &[t.mira])?;
        assert_eq!(t.heard_by(&g)?, [t.mira]);
        Ok(())
    })
    .await;
}
