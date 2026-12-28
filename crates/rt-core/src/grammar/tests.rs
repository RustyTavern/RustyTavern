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
    read(original, &format!("<reply>\n{fixed}\n</reply>"))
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
        assert_eq!(read(RUN_ON, &answer).as_deref(), Ok(FIXED), "{answer}");
    }
    for answer in [
        FIXED.to_string(),
        format!("{FIXED}\n</reply>"),
        format!("<reply>{FIXED}"),
        format!("{FIXED}\n\nI corrected two commas. Let me know if you want more changes!"),
        "<reply> </reply>".into(),
        format!("<reply>{FIXED}</reply> or <reply>{FIXED}</reply>"),
    ] {
        assert!(read(RUN_ON, &answer).is_err(), "{answer}");
    }
    // The reply has the mark itself, and the answer stops after it.
    let quoted = "She types </reply> and waits for him";
    taken(quoted, "She types </reply> and waits for him.");
    assert!(read(quoted, "<reply>She types </reply> and").is_err());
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
        ("She pays 10 coins", "She pays 100 coins, and more."),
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
