// SPDX-License-Identifier: AGPL-3.0-or-later

//! Messages for chat-completion backends, and the reshaping some of them
//! need: Anthropic and Gemini take the system prompt apart from the turns
//! and want turns that start with the user.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

/// The leading system messages joined, then the turns, with later system
/// messages folded into user turns and neighbours of the same role
/// merged. With `user_first`, a turn list that would start with the
/// assistant (a card's greeting) gets a short user turn in front.
pub fn split(messages: &[Message], user_first: bool) -> (String, Vec<(Role, String)>) {
    let mut system: Vec<&str> = Vec::new();
    let mut turns: Vec<(Role, String)> = Vec::new();
    for m in messages {
        let text = m.content.trim();
        if text.is_empty() {
            continue;
        }
        let role = match m.role {
            Role::System if turns.is_empty() => {
                system.push(text);
                continue;
            }
            Role::System | Role::User => Role::User,
            Role::Assistant => Role::Assistant,
        };
        match turns.last_mut() {
            Some((r, t)) if *r == role => {
                t.push_str("\n\n");
                t.push_str(text);
            }
            _ => turns.push((role, text.to_string())),
        }
    }
    if user_first && turns.first().is_none_or(|(r, _)| *r == Role::Assistant) {
        turns.insert(0, (Role::User, "[Start]".to_string()));
    }
    (system.join("\n\n"), turns)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(role: Role, content: &str) -> Message {
        Message {
            role,
            content: content.into(),
        }
    }

    #[test]
    fn system_first_then_merged_turns() {
        let (system, turns) = split(
            &[
                m(Role::System, "Rules."),
                m(Role::System, "Card."),
                m(Role::Assistant, "Hello!"),
                m(Role::User, "Hi."),
                m(Role::System, "Note."),
                m(Role::Assistant, "  "),
                m(Role::Assistant, "Well?"),
            ],
            true,
        );
        assert_eq!(system, "Rules.\n\nCard.");
        assert_eq!(
            turns,
            [
                (Role::User, "[Start]".to_string()),
                (Role::Assistant, "Hello!".to_string()),
                (Role::User, "Hi.\n\nNote.".to_string()),
                (Role::Assistant, "Well?".to_string()),
            ]
        );
        assert_eq!(split(&[m(Role::User, "a")], false).1.len(), 1);
    }
}
