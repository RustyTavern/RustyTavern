// SPDX-License-Identifier: AGPL-3.0-or-later

//! A memory of a scene (MEM-02) or of an arc of scenes (MEM-07): what to ask
//! a model, and how to read its answer.

pub const MAX_TITLE: usize = 200;
pub const MAX_KEYWORDS: usize = 100;
pub const MAX_KEYWORD: usize = 500;

/// What to write when the user set no prompt. Our own wording; prompt
/// text, so it is not translated. `{{char}}` and `{{user}}` are filled in.
pub const DEFAULT_PROMPT: &str = "Above is one scene from a story between {{user}} and {{char}}. \
Write a memory of it that can replace the scene when the story goes on. Say what happened and in \
what order, who was there, where and when, and what changed between them. Keep promises, plans, \
secrets, injuries, gifts and anything else a later scene may come back to. Use only what the \
scene says. Write plain prose in the past tense, as briefly as that allows.";

/// Added after the prompt, also the user's own, so the answer can be read.
pub const FORM: &str = "Answer in this form and with nothing else:\n\n\
Title: a short name for the scene\n\
Keywords: 3 to 8 names, places or things from the scene, separated by commas\n\
Memory: the memory itself";

/// [`DEFAULT_PROMPT`] for combining several memories into one.
pub const DEFAULT_COMBINE_PROMPT: &str = "Above are memories of a story between {{user}} and \
{{char}}, in order. Write one memory of all of it that can replace them when the story goes on. \
Say how it began, what led to what, and how things stand at the end. Keep promises, plans, \
secrets, injuries, gifts and anything else a later scene may come back to, and leave out detail \
that no longer matters. Use only what the memories say. Write plain prose in the past tense, \
clearly shorter than the memories together.";

/// [`FORM`] for combining several memories into one.
pub const COMBINE_FORM: &str = "Answer in this form and with nothing else:\n\n\
Title: a short name for this part of the story\n\
Keywords: 3 to 8 names, places or things from the memories, separated by commas\n\
Memory: the memory itself";

/// Put before the memories that come before the scene.
pub const EARLIER: &str =
    "What happened before this scene, so you know it. Do not repeat it in your answer.";

/// A model's answer, read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub title: String,
    pub content: String,
    pub keywords: Vec<String>,
}

const QUOTES: [char; 7] = ['"', '\'', '“', '”', '*', '_', '`'];

/// What follows `label` on a line such as `**Title:** The gate`.
fn after<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let line = line.trim_start_matches(['#', '*', '_', ' ', '\t']);
    let rest = line
        .get(..label.len())
        .filter(|l| l.eq_ignore_ascii_case(label))
        .map(|_| &line[label.len()..])?;
    let rest = rest.trim_start_matches(['*', '_', ' ']).strip_prefix(':')?;
    // Closes bold text that began before the label.
    let rest = rest.strip_prefix("**").unwrap_or(rest);
    Some(rest.trim())
}

fn keywords(line: &str) -> Vec<String> {
    line.trim_matches(['[', ']', '.', ' '])
        .split(',')
        .map(|k| k.trim().trim_matches(QUOTES).trim())
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .collect()
}

/// Reads an answer in the form of [`FORM`]. Nothing the model wrote is
/// lost: other text around the form stays in the memory, and an answer in
/// another form is the memory, without a title.
pub fn read(answer: &str) -> Draft {
    in_form(answer).unwrap_or_else(|| Draft {
        content: answer.trim().to_string(),
        ..Draft::default()
    })
}

fn in_form(answer: &str) -> Option<Draft> {
    let lines: Vec<&str> = answer.trim().lines().collect();
    let start = lines.iter().position(|l| after(l, "memory").is_some())?;
    let mut title = None;
    let mut words = None;
    let mut content = String::new();
    for line in &lines[..start] {
        if let (None, Some(t)) = (&title, after(line, "title")) {
            title = Some(t.trim_matches(QUOTES).trim().to_string());
        } else if let (None, Some(k)) = (&words, after(line, "keywords")) {
            words = Some(keywords(k));
        } else {
            content.push_str(line);
            content.push('\n');
        }
    }
    let mut end = lines.len();
    // Some models put the keywords last.
    if words.is_none()
        && end > start + 1
        && let Some(k) = after(lines[end - 1], "keywords")
    {
        words = Some(keywords(k));
        end -= 1;
    }
    content.push_str(after(lines[start], "memory")?);
    for line in &lines[start + 1..end] {
        content.push('\n');
        content.push_str(line);
    }
    let draft = Draft {
        title: title?,
        content: content.trim().to_string(),
        keywords: words.unwrap_or_default(),
    };
    let fits = !draft.content.is_empty()
        && draft.title.chars().count() <= MAX_TITLE
        && draft.keywords.len() <= MAX_KEYWORDS
        && draft
            .keywords
            .iter()
            .all(|k| k.chars().count() <= MAX_KEYWORD);
    fits.then_some(draft)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(title: &str, content: &str, keywords: &[&str]) -> Draft {
        Draft {
            title: title.into(),
            content: content.into(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
        }
    }

    #[test]
    fn reads_the_form_it_asks_for() {
        assert_eq!(
            read(
                "Title: The gate\nKeywords: gate, Rin, old key\nMemory: They met.\n\nRin said: go."
            ),
            draft(
                "The gate",
                "They met.\n\nRin said: go.",
                &["gate", "Rin", "old key"]
            )
        );
    }

    #[test]
    fn reads_the_ways_models_dress_it_up() {
        assert_eq!(
            read(
                "**Title:** \"The gate\"\n\n**Keywords**: [\"gate\", Rin]\n\n## Memory:\nThey met.\n"
            ),
            draft("The gate", "They met.", &["gate", "Rin"])
        );
        assert_eq!(
            read("title: The gate\nmemory: They met.\nkeywords: gate."),
            draft("The gate", "They met.", &["gate"])
        );
        assert_eq!(
            read("Title: The gate\nMemory: **Rin** left."),
            draft("The gate", "**Rin** left.", &[])
        );
    }

    #[test]
    fn never_throws_text_away() {
        assert_eq!(
            read("Sure!\nTitle: The gate\nMemory: They met."),
            draft("The gate", "Sure!\nThey met.", &[])
        );
        for odd in [
            "They met at the gate.",
            "Title: The gate\nKeywords: gate",
            "Title: The gate\nMemory:",
            "Memory: no title here",
            "Titleé: x\nMemoryé: y",
        ] {
            assert_eq!(read(odd), draft("", odd, &[]));
        }
        let long = format!("Title: {}\nMemory: x", "a".repeat(MAX_TITLE + 1));
        assert_eq!(read(&long), draft("", &long, &[]));
        assert_eq!(read("  "), Draft::default());
    }
}
