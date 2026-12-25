// SPDX-License-Identifier: AGPL-3.0-or-later

//! An entry about one topic (MEM-06): what to ask a model, and how to read
//! its answer. Our own wording; prompt text, so it is not translated.
//! `{{char}}`, `{{user}}` and `{{topic}}` are filled in.

/// For a new entry.
pub const NEW_PROMPT: &str = "Above are memories of a story between {{user}} and {{char}}, in \
order. Write one entry about this topic: {{topic}}\n\n\
Say what the memories tell about it: how it began, what happened to it, who is part of it, and \
how it stands at the end. Leave out everything that has nothing to do with it. Use only what the \
memories say. Write plain prose in the past tense, as briefly as that allows.";

/// For bringing one up to date.
pub const UPDATE_PROMPT: &str = "Above are an entry about one topic of a story between {{user}} \
and {{char}}, and then memories of the story that are new or were changed since the entry was \
written, in order. The topic: {{topic}}\n\n\
Write the entry again so that it holds what the memories add. Keep what is still true, correct \
what is not, and say how the topic stands now. Leave out everything that has nothing to do with \
it. Use only what the entry and the memories say. Write plain prose in the past tense, as briefly \
as that allows.";

/// Added after either prompt, so the answer can be read.
pub const FORM: &str = "Answer with the text of the entry and nothing else, without a title. If \
the memories say nothing about the topic, answer with only this word: NOTHING";

/// Put before the entry to update.
pub const ENTRY: &str = "The entry as it is now:";

/// The text of the entry in a model's answer. `None` when it says that the
/// memories hold nothing about the topic.
pub fn read(answer: &str) -> Option<&str> {
    let answer = answer.trim();
    let word = answer.trim_matches(|c: char| !c.is_alphanumeric());
    (!word.eq_ignore_ascii_case("nothing")).then_some(answer)
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn tells_nothing_from_text() {
        for none in ["NOTHING", " nothing.\n", "**NOTHING**", "\"Nothing\""] {
            assert_eq!(read(none), None, "{none}");
        }
        for text in [
            "Nothing came of the promise.",
            "They swore.",
            "",
            "NOTHING\n\nElse.",
        ] {
            assert_eq!(read(text), Some(text));
        }
        assert_eq!(read(" They swore.\n"), Some("They swore."));
    }
}
