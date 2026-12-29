// SPDX-License-Identifier: AGPL-3.0-or-later

use super::*;

const RUN_ON: &str = "she dont like the rain it falls on teh roof and {{user}} waits";
const FIXED: &str = "She doesn't like the rain. It falls on the roof, and {{user}} waits.";
const P1: &str = "She opens the gate and walks slowly down the long gravel path toward the old \
house, her lantern swinging, while the wind pulls at her coat and the dogs bark somewhere behind \
the barn.";
const P2: &str = "Nobody answers when she knocks. She tries the handle and finds it unlocked, so \
she steps inside and calls out for {{user}} twice, listening to the clock.";
const P3: &str = "Then she draws the knife. \"I know you killed him,\" she says.";

fn repair(original: &str, fixed: &str) -> Result<String, &'static str> {
    saved(original, &format!("<reply>\n{fixed}\n</reply>"))
}

/// What is saved without asking.
fn saved(original: &str, answer: &str) -> Result<String, &'static str> {
    match read(original, answer, DEFAULT_LIMIT)? {
        Fix::Repair(text) => Ok(text),
        Fix::Review { why, .. } => Err(why),
    }
}

#[track_caller]
fn taken(original: &str, fixed: &str) {
    assert_eq!(repair(original, fixed).as_deref(), Ok(fixed), "{original}");
}

#[track_caller]
fn refused(original: &str, fixed: &str) {
    assert!(repair(original, fixed).is_err(), "{original}\n-> {fixed}");
}

#[test]
fn takes_only_what_is_between_the_marks() {
    for answer in [
        format!("<reply>\n{FIXED}\n</reply>"),
        format!("Sure!\n<reply>{FIXED}</reply>\nI fixed two errors."),
    ] {
        assert_eq!(saved(RUN_ON, &answer).as_deref(), Ok(FIXED), "{answer}");
    }
    for answer in [
        FIXED.to_string(),
        format!("{FIXED}\n</reply>"),
        format!("<reply>{FIXED}"),
        format!("{FIXED}\n\nI corrected two commas. Let me know if you want more changes!"),
        "<reply> </reply>".into(),
        format!("<reply>{FIXED}</reply> or <reply>{FIXED}</reply>"),
    ] {
        assert!(read(RUN_ON, &answer, DEFAULT_LIMIT).is_err(), "{answer}");
    }
    // The reply has the mark itself, and the answer stops after it.
    let quoted = "She types </reply> and waits for him";
    taken(quoted, "She types </reply> and waits for him.");
    assert!(read(quoted, "<reply>She types </reply> and", DEFAULT_LIMIT).is_err());
}

#[test]
fn a_whole_answer_that_changes_too_much_is_left_to_a_person() {
    let rewrite = "Thunder rolls over the hills while {{user}} waits.";
    for text in [rewrite, "She doesn't like the rain and {{user}} waits."] {
        let answer = format!("Here you go:\n<reply>\n{text}\n</reply>\nI fixed it.");
        match read(RUN_ON, &answer, DEFAULT_LIMIT) {
            Ok(Fix::Review { text: t, why }) => {
                assert_eq!(t, text);
                assert!(!why.is_empty());
            }
            other => panic!("{other:?}"),
        }
    }
    // Never one that is not whole, or that lost a variable.
    for answer in [
        rewrite.to_string(),
        format!("<reply>{rewrite}"),
        "<reply>Thunder rolls over the hills.</reply>".into(),
        "<reply></reply>".into(),
    ] {
        assert!(read(RUN_ON, &answer, DEFAULT_LIMIT).is_err(), "{answer}");
    }
}

#[test]
fn takes_word_for_word_repairs_of_bad_grammar() {
    for (before, after) in [
        (
            "she walk too the dor an open it slow she look out side an see him stand their in teh rane he dont say nothin",
            "She walks to the door and opens it slowly. She looks outside and sees him standing there in the rain. He doesn't say anything.",
        ),
        (
            "She walk to the window and look at the rain. It fall hard on the roof, and she think about him.",
            "She walks to the window and looks at the rain. It falls hard on the roof, and she thinks about him.",
        ),
        (
            "him walk to she and say hello how is you",
            "He walks to her and says, \"Hello, how are you?\"",
        ),
        (
            "The well-known man re-reads the e-mail",
            "The well known man rereads the email.",
        ),
        (
            "ele nao esta aqui, voce nao pode entrar, a mae ja saiu",
            "Ele não está aqui, você não pode entrar, a mãe já saiu.",
        ),
        ("helo ther", "Hello there."),
        ("we was late", "We were late."),
        ("me is here", "I am here."),
        ("I dont want no trouble", "I don't want any trouble."),
        (
            "he say nothing about it to her",
            "He doesn't say anything about it to her.",
        ),
        ("he aint never seen it", "He has never seen it."),
        (
            "she open door and walk to window",
            "She opens the door and walks to the window.",
        ),
        (
            "you are here why did Ann leave",
            "Are you here? Why did Ann leave?",
        ),
        ("彼女は門を開けた彼は待つ", "彼女は門を開けた。彼は待つ。"),
    ] {
        taken(before, after);
    }
}

#[test]
fn refuses_a_passage_that_came_or_went() {
    let all = format!("{P1}\n\n{P2}\n\n{P3}");
    let start = format!("{P1}\n\n{P2}");
    refused(&all, &start);
    refused(&start, &all);
    refused(&all, &format!("{P3}\n\n{P1}\n\n{P2}"));
    refused(&all, &all.replace("\n\n", " "));
    // Inside one paragraph, long or short, at the end or not.
    let one = format!("{P1} {P2}");
    refused(&one, P1);
    refused(&format!("{one} He left."), &one);
    refused(&one, &format!("{one} He left."));
    refused(&one, &one.replace(", her lantern swinging,", ""));
    refused(
        &one,
        &one.replace("the old house", "a mansion of black stone and glass"),
    );
}

#[test]
fn refuses_another_meaning() {
    for (before, after) in [
        (
            "I do not love you, and I never will.",
            "I do love you, and I will.",
        ),
        (
            "Ann killed Bob. She did not regret it.",
            "Bob killed Ann. She did not regret it.",
        ),
        (
            "ann killed bob and she did not regret it",
            "Bob killed Ann, and she did not regret it.",
        ),
        ("\"Yes.\"", "\"No.\""),
        ("\"Okay.\"", "\"No errors.\""),
        ("He refuses.", "She agrees."),
        // Another negation nearby is no excuse.
        ("No, I do not love you.", "No, I do love you."),
        ("no i dont love you", "No, I do love you."),
        ("No, I don't want to go.", "No, I want to go."),
        ("No, I love you.", "No, I don't love you."),
        (
            "She did not open it, and nobody came.",
            "She did open it and nobody came.",
        ),
        (
            "She will not run. Nothing scares her.",
            "She will run. Nothing scares her.",
        ),
        (
            "彼女は門を開けた彼は待つ",
            "雨が降り続いている。誰もいない。",
        ),
    ] {
        refused(before, after);
    }
    refused(RUN_ON, &FIXED.replace("{{user}}", "Ann"));
    refused(
        RUN_ON,
        "Thunder rolls over the hills while {{user}} waits by the old gate.",
    );
}

#[test]
fn refuses_lost_markup() {
    let marked = "*She smiles.* \"Stay,\" she says.\n\n**He goes.**";
    refused(marked, "She smiles. \"Stay,\" she says.\n\nHe goes.");
    refused(marked, "*She smiles.* Stay, she says.\n\n**He goes.**");
    let image = format!("{P1}\n\n![a](/api/images/ab12.png)");
    refused(&image, P1);
    refused(&image, &image.replace("ab12", "ab13"));
    refused(
        "Look at https://a.example/x now",
        "Look at https://a.example/y now.",
    );
    // A missing quotation mark may be added, and the style may change.
    taken("\"Stay, she says.", "“Stay,” she says.");
}

#[test]
fn a_very_long_line_can_be_compared() {
    let long = format!("{P1} ").repeat(300);
    let fixed = long.trim().to_string();
    taken(&long, &fixed);
    refused(&long, &format!("{}{P1}", fixed.replacen(P1, "", 3)));
}

#[test]
fn refuses_small_changes_hidden_in_a_long_reply() {
    for (before, after) in [
        ("He loves her deeply.", "She hates him now."),
        ("Stay with me.", "Leave this house."),
        ("Stay.", "Leave."),
        (
            "He waits there with 10 men.",
            "He waits there with 100 men.",
        ),
        (
            "At night she calls Ann twice.",
            "At night she calls Bob twice.",
        ),
        (
            "At night she calls Ann twice.",
            "At night she calls him twice.",
        ),
    ] {
        let long = |line: &str| format!("{P1}\n\n{line}\n\n{P2}");
        refused(&long(before), &long(after));
    }
    // A few words here and there, all through the reply.
    let long = format!("{P1}\n\n{P2}");
    let thin = |line: &str| {
        let words = line.split(' ').enumerate();
        let kept = words.filter(|(n, w)| n % 8 != 5 || w.contains('{'));
        kept.map(|(_, w)| w).collect::<Vec<_>>().join(" ")
    };
    refused(
        &long.repeat(3),
        &long
            .repeat(3)
            .lines()
            .map(thin)
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

#[test]
fn refuses_every_dropped_or_added_run_of_words() {
    let text = format!("{P1} {P2} She calls again, and she waits by the stairs.");
    let words: Vec<&str> = text.split(' ').collect();
    for run in 3..=12 {
        for at in 0..=words.len() - run {
            let left = [&words[..at], &words[at + run..]].concat().join(" ");
            refused(&text, &left);
            refused(&left, &text);
        }
    }
}

/// Whether a fix is saved without asking at this limit.
fn at(limit: u32, original: &str, fixed: &str) -> bool {
    let answer = format!("<reply>{fixed}</reply>");
    matches!(read(original, &answer, limit), Ok(Fix::Repair(_)))
}

#[test]
fn a_higher_limit_takes_more_changed_words() {
    let before = "The old man walks slowly to the big red door and knocks on it twice.";
    // 5 of 15 words, one of them respelled.
    let after = "The old man limps slowly toward the huge red gate and knocks at it twice.";
    assert!(!at(DEFAULT_LIMIT, before, after));
    assert!(at(50, before, after));
    // 4 words in a row, of 26.
    let row =
        |s: &str| format!("{s} while the lantern swings in the wind and the dogs bark loudly.");
    let (before, after) = (
        row("Then the old man went away from the narrow stone bridge"),
        row("Then the old man vanished somewhere beyond that narrow stone bridge"),
    );
    assert!(at(75, &before, &after));
    let gone = row("Then the old man vanished");
    assert!(!at(DEFAULT_LIMIT, &before, &gone));
}

#[test]
fn a_lower_limit_takes_fewer_and_none_takes_only_respelled_words() {
    let (before, after) = (
        "She waits by the old gate and look at him in rain.",
        "She waits by the old gate and looks at him in the rain.",
    );
    assert!(at(DEFAULT_LIMIT, before, after));
    assert!(at(10, before, after));
    assert!(!at(0, before, after));
    assert!(at(0, "helo ther", "Hello there."));
}

#[test]
fn below_the_highest_limit_another_meaning_always_asks() {
    for (before, after) in [
        (
            "I do not love you, and I am sure.",
            "I do love you, and I am sure.",
        ),
        (
            "He waits there with 10 men.",
            "He waits there with 100 men.",
        ),
        (
            "At night she calls Ann twice.",
            "At night she calls Bob twice.",
        ),
        ("*She smiles.* He goes home.", "She smiles. He goes home."),
        ("She smiles.\n\nHe goes home.", "She smiles. He goes home."),
        (
            "She smiles and goes home.",
            "She smiles and goes home. He stays.",
        ),
    ] {
        for limit in [0, DEFAULT_LIMIT, 60, 99, 100, 1000] {
            assert_eq!(at(limit, before, after), limit >= 100, "{limit}: {after}");
        }
    }
}

#[test]
fn no_limit_takes_an_answer_that_is_not_whole() {
    for limit in [0, DEFAULT_LIMIT, 100] {
        for answer in [
            FIXED.to_string(),
            format!("<reply>{FIXED}"),
            "<reply> </reply>".into(),
            format!("<reply>{}</reply>", FIXED.replace("{{user}}", "Ann")),
        ] {
            assert!(read(RUN_ON, &answer, limit).is_err(), "{limit}: {answer}");
        }
    }
}
