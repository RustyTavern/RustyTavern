// SPDX-License-Identifier: AGPL-3.0-or-later

//! The prompt builder (PRM-01), first version: one text-completion prompt
//! from the system prompt, card fields, persona, chat history, author's note
//! and depth injections, wrapped in an instruct format and fitted to the
//! context size by dropping the oldest history first.
//!
//! Pure: callers pass everything in, including how to count tokens, so the
//! same code runs in the server, in tests and in the prompt inspector.

pub mod diff;
pub mod finish;
pub mod format;
pub mod lore;
pub mod macros;
pub mod recall;
pub mod scripts;
pub mod st;
pub mod summary;

use serde::{Deserialize, Serialize};

pub use diff::{Change, SegmentDiff, diff};
pub use format::Format;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    System,
    User,
    /// Also read as `assistant`, the name most APIs use.
    #[serde(alias = "assistant")]
    Character,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub role: Role,
    pub name: String,
    pub text: String,
}

/// Text placed `depth` messages from the end of the history (0 = after the
/// last message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Injection {
    pub source: String,
    pub text: String,
    pub depth: usize,
    pub role: Role,
    /// Always kept, also at a depth the history that fits does not reach:
    /// it stands in for messages that are no longer in the history.
    pub keep: bool,
}

/// What the next reply is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Reply {
    /// The character answers.
    #[default]
    Character,
    /// Write the user's next message (impersonate).
    User,
    /// Carry on from this text, which ends the prompt as is.
    Continue {
        role: Role,
        name: String,
        text: String,
    },
    /// Not a turn in the chat: the model answers [`Input::request`] as
    /// itself.
    Text,
}

/// One place in a prompt whose order the caller gives ([`Input::order`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Always kept. Left out when its macros leave nothing.
    Text {
        source: String,
        role: Role,
        text: String,
    },
    /// Those next to each other are sent as one turn.
    Field(Field),
    LoreBefore,
    LoreAfter,
    Members,
    Examples,
    /// [`Input::memories`]. Right before the history when the order does not
    /// have it, and so is the summary.
    Memories,
    /// [`Input::before_history`].
    Summary,
    History,
}

/// A text with a field of its own in [`Input`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    SystemPrompt,
    Description,
    Personality,
    Scenario,
    Persona,
}

impl Field {
    /// Their macros run in this order.
    const ALL: [Field; 5] = [
        Field::SystemPrompt,
        Field::Description,
        Field::Personality,
        Field::Scenario,
        Field::Persona,
    ];

    /// For the inspector.
    fn label(self) -> &'static str {
        match self {
            Field::SystemPrompt => "system prompt",
            Field::Description => "description",
            Field::Personality => "personality",
            Field::Scenario => "scenario",
            Field::Persona => "persona",
        }
    }

    /// The text with the wording around it. Empty when there is none.
    fn text(self, input: &Input) -> String {
        let of = |text: &str, before: String| match text.trim() {
            "" => String::new(),
            text => format!("{before}{text}"),
        };
        let name = &input.char_name;
        match self {
            Field::SystemPrompt => input.system_prompt.clone(),
            Field::Description => of(&input.description, String::new()),
            Field::Personality => of(&input.personality, format!("{name}'s personality: ")),
            // It tells of the character alone with the user, which is seldom
            // where a group is.
            Field::Scenario if !input.others.is_empty() && !input.shared_scenario => of(
                &input.scenario,
                format!(
                    "{name}'s usual scenario, only as background where the messages show \
                     another scene: "
                ),
            ),
            Field::Scenario => of(&input.scenario, format!("{name} scenario: ")),
            Field::Persona => of(&input.persona, format!("About {}: ", input.user_name)),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Input {
    pub format: Format,
    pub char_name: String,
    pub user_name: String,
    pub system_prompt: String,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub persona: String,
    /// The card's example dialogue, `<START>` separated.
    pub examples: String,
    /// The card's post-history instructions (V2 `post_history_instructions`).
    pub post_history: String,
    /// What the user asked of this one reply (AST-01), as they typed it.
    /// Always kept, last before the reply. Blank for none.
    pub instruction: String,
    /// The message to rewrite as `instruction` asks (AST-07), always kept,
    /// right before it. Blank when the reply is a new one.
    pub revise: String,
    /// What a text job asks, after everything else and always kept. Sent as
    /// written: it may hold a card or a chat whose macros must stay.
    pub request: Vec<Message>,
    /// World Info placed before and after the card, as `(source, text)`.
    /// Entries placed at a depth go in `injections`.
    pub lore_before: Vec<(String, String)>,
    pub lore_after: Vec<(String, String)>,
    /// Other group members whose cards stay in the prompt, as `(name, text)`.
    pub members: Vec<(String, String)>,
    /// The names of everyone else in a group chat, apart from the user. The
    /// prompt then ends by saying whose turn it is. Empty for a solo chat.
    pub others: Vec<String>,
    /// `scenario` was written for the whole group, not on the speaker's card.
    pub shared_scenario: bool,
    /// The speaker has written in this chat before, also in a message that
    /// is left out of the prompt.
    pub spoke_before: bool,
    /// Memories that are not at a depth, right before the summary and always
    /// kept, as `(source, text)`.
    pub memories: Vec<(String, String)>,
    /// Placed right before the chat history and always kept, as
    /// `(source, text)`: the chat summary (see [`summary`]).
    pub before_history: Vec<(String, String)>,
    /// Oldest first, hidden messages already left out.
    pub history: Vec<Turn>,
    /// How many of the newest turns follow each other in the chat with no
    /// message left out between them. Whom the user answered, and who wrote
    /// last, is only looked for in these.
    pub unbroken: usize,
    pub injections: Vec<Injection>,
    pub reply: Reply,
    /// Explains the tools the model can call (EXT-03), after the card and
    /// always kept. Chat backends get the tools apart from the messages;
    /// for them this only counts toward the size. Blank for none.
    pub tools: String,
    /// The tool calls this reply made so far, after the start of the reply
    /// and always kept.
    pub rounds: Vec<Round>,
    pub context_length: usize,
    pub max_tokens: usize,
    pub macros: MacroEnv,
    /// The order of the prompt's parts, from the user or a preset. The system
    /// prompt, the card and the post-history instructions are sent only where
    /// it has them. Empty for the built-in order.
    pub order: Vec<Piece>,
    /// Also build the prompt as messages, for chat-completion backends.
    /// Use [`Format::chat`] with it.
    pub chat: bool,
}

/// One time the model stopped its reply to call tools.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Round {
    /// The model's words and calls, exactly as it wrote them.
    pub said: String,
    /// What came back.
    pub results: String,
    /// The preset put it there, not the model (PRM-16).
    pub preset: bool,
}

/// What macros can see besides the names (PRM-03).
#[derive(Debug, Clone, Default)]
pub struct MacroEnv {
    pub clock: macros::Clock,
    /// Seeds `{{random}}` and `{{roll}}` for this build.
    pub seed: u64,
    /// Seeds `{{pick}}`, so its choices hold for the chat.
    pub pick_seed: u64,
    pub vars: std::collections::BTreeMap<String, String>,
    pub globals: std::collections::BTreeMap<String, String>,
}

/// One message for a chat-completion backend. `Character` is the
/// assistant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

/// The segments as messages: neighbours with the same role are joined,
/// and the reply start becomes what the backend needs to write the right
/// turn (nothing for the character, an instruction for the user's turn,
/// the unfinished text to carry on from).
fn messages(segments: &[Segment], input: &Input) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let mut push = |role: Role, text: &str| {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(last) if last.role == role => {
                last.content.push_str("\n\n");
                last.content.push_str(text);
            }
            _ => out.push(Message {
                role,
                content: text.to_string(),
            }),
        }
    };
    for s in segments {
        // Chat backends take these in fields of their own.
        if TOOL_SOURCES.contains(&s.source.as_str()) {
            continue;
        }
        if s.source != "reply start" {
            push(s.role, &s.text);
            continue;
        }
        match &input.reply {
            Reply::Character | Reply::Text => {}
            Reply::User => push(
                Role::System,
                &format!(
                    "Write {}'s next message in the chat, as {}.",
                    input.user_name, input.user_name
                ),
            ),
            Reply::Continue { .. } => push(s.role, &s.text),
        }
    }
    out
}

/// The inspector's label for the words that come from [`Input::others`].
pub const TURN_SOURCE: &str = "whose turn it is";

/// The inspector's label for [`Input::instruction`].
pub const INSTRUCTION_SOURCE: &str = "instruction for this reply";

/// The inspector's label for [`Input::revise`].
pub const REVISE_SOURCE: &str = "reply being revised";

/// The inspector's label for [`Input::request`].
pub const REQUEST_SOURCE: &str = "request";

/// The inspector's label for [`Input::tools`].
pub const TOOLS_SOURCE: &str = "tools";
/// The inspector's labels for [`Input::rounds`].
pub const CALLS_SOURCE: &str = "tool calls";
pub const RESULTS_SOURCE: &str = "tool results";
/// The same for a round the preset put there (PRM-16).
pub const PRESET_CALLS_SOURCE: &str = "tool calls from the preset";
pub const PRESET_RESULTS_SOURCE: &str = "tool results from the preset";

const TOOL_SOURCES: [&str; 5] = [
    TOOLS_SOURCE,
    CALLS_SOURCE,
    RESULTS_SOURCE,
    PRESET_CALLS_SOURCE,
    PRESET_RESULTS_SOURCE,
];

/// Runs the macros of a text that is not part of the prompt itself, such as
/// a tool's answer. Variables it sets are not kept. `nonce` tells one text's
/// dice from another's.
pub fn expand(input: &Input, text: &str, nonce: u64) -> String {
    let mut random = dice(input.macros.seed ^ nonce.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    macros::expand(text, &mut macro_ctx(input, &mut random))
}

/// A small xorshift: macros need cheap, seedable randomness, not anything
/// secure.
fn dice(seed: u64) -> impl FnMut() -> f64 {
    let mut state = seed | 1;
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn macro_ctx<'a>(input: &'a Input, random: &'a mut dyn FnMut() -> f64) -> macros::Ctx<'a> {
    macros::Ctx {
        char_name: &input.char_name,
        user_name: &input.user_name,
        clock: input.macros.clock,
        random,
        pick_seed: input.macros.pick_seed,
        vars: input.macros.vars.clone(),
        globals: input.macros.globals.clone(),
        vars_changed: false,
        globals_changed: false,
    }
}

/// The rounds of [`Input::rounds`], to go right after the start of the
/// reply: what the model wrote ends that turn, the results follow in one of
/// their own, and the reply starts again. Nothing before it changes, so a
/// backend's prompt cache still holds the rest. Macros are left alone.
pub fn rounds(input: &Input, count: &dyn Fn(&str) -> usize) -> Vec<Segment> {
    let f = &input.format;
    let mut out = Vec::new();
    for r in &input.rounds {
        let said = format!("{}{}", r.said, f.char_suffix);
        let (calls, answers) = if r.preset {
            (PRESET_CALLS_SOURCE, PRESET_RESULTS_SOURCE)
        } else {
            (CALLS_SOURCE, RESULTS_SOURCE)
        };
        out.push(seg(calls, Role::Character, said, count));
        let results = f.wrap(Role::System, "", &r.results, false);
        out.push(seg(answers, Role::System, results, count));
        let start = f.open(Role::Character, &input.char_name);
        out.push(seg("reply start", Role::Character, start, count));
    }
    out
}

/// Tells the group's characters apart (#998). Without it the model takes
/// what was said to another character as said to the speaker, or claims what
/// another did. `None` in a solo chat, when no character writes and when
/// another member has the same name.
fn whose_turn(input: &Input) -> Option<String> {
    let (name, what) = match &input.reply {
        Reply::Character => (&input.char_name, "next message"),
        Reply::Continue {
            role: Role::Character,
            name,
            ..
        } => (name, "message, from where it stops"),
        _ => return None,
    };
    if input.others.contains(name) {
        return None;
    }
    let others = any_of(&input.others)?;
    let mut out = String::from("[");
    let to = answered(input, name);
    if let Some(to) = &to {
        out += &format!(
            "Unless {}'s last message says otherwise, it answers {to} and was not said to {name}. ",
            input.user_name
        );
    }
    let company = joins(input);
    if let Some(company) = &company {
        // A user who goes to the speaker instead says so.
        if input.history.iter().any(|t| t.role == Role::User) {
            out += &format!("Unless {}'s last message says otherwise, ", input.user_name);
        }
        out += &format!("{name} has come to where {company}, and is with them now. ");
    }
    if to.is_some() {
        // Without the place, a model puts the speaker outside the room. Told
        // that they heard it, they know whispers and what was said elsewhere
        // (#1010).
        if company.is_none() {
            out += &format!("Unless the messages show otherwise, {name} is in the same place. ");
        }
        out += &format!(
            "{name} does not know what is whispered to someone else or said in another place. "
        );
    }
    out += &format!(
        "What {others} said and did is not something {name} said or did. Write only {name}'s \
         {what}.]"
    );
    Some(out)
}

/// Who is in the scene the speaker comes into, as "Ann and Rin are". A model
/// often puts someone new in the place of their own card's scenario instead
/// (#1008). Naming who they are with works where naming the scene does not.
/// `None` once they have written: their own messages then say where they are.
fn joins(input: &Input) -> Option<String> {
    if input.spoke_before
        || input.shared_scenario
        || input.scenario.trim().is_empty()
        || input.history.is_empty()
    {
        return None;
    }
    // Past a left out message, someone else can be the last who wrote.
    let mut turns = input.history.iter().rev().take(input.unbroken);
    let last = turns.find(|t| t.role == Role::Character);
    let user = &input.user_name;
    Some(match last {
        Some(t) if input.others.contains(&t.name) => format!("{} and {user} are", t.name),
        // Nobody wrote yet, a summary has it, or they left the chat.
        _ => format!("{user} is"),
    })
}

/// Whom the user's newest message answers: the other characters who wrote
/// right before it. `None` when the speaker is one of them or is named in it,
/// when a character wrote last, or when a message between is left out.
fn answered(input: &Input, speaker: &str) -> Option<String> {
    let mut turns = input.history.iter().rev().take(input.unbroken).peekable();
    let mut said = false;
    while let Some(t) = turns.next_if(|t| t.role == Role::User) {
        if rt_core::group::named(&t.text, speaker, &input.others) {
            return None;
        }
        said = true;
    }
    let mut to: Vec<String> = Vec::new();
    while let Some(t) = turns.next_if(|t| t.role == Role::Character) {
        // A name that is no other member's can be the speaker's old one.
        if !input.others.contains(&t.name) {
            return None;
        }
        if !to.contains(&t.name) {
            to.insert(0, t.name.clone());
        }
    }
    any_of(&to).filter(|_| said)
}

/// `A, B or C`. `None` for no names.
fn any_of(names: &[String]) -> Option<String> {
    let (last, rest) = names.split_last()?;
    Some(if rest.is_empty() {
        last.clone()
    } else {
        format!("{} or {last}", rest.join(", "))
    })
}

/// The message to rewrite, marked as a draft: as a turn of its own the
/// model would answer it instead.
fn revised(input: &Input) -> Option<String> {
    let text = input.revise.trim();
    (!text.is_empty()).then(|| {
        format!(
            "[Current draft of {}'s next message]\n{text}\n[End of the draft]",
            input.char_name
        )
    })
}

/// Words the user's instruction for whoever writes the reply. `None` when
/// there is none. The brackets and the name keep a model from reading it as
/// part of the story or as something a character said.
fn instruction(input: &Input) -> Option<String> {
    let text = input.instruction.trim();
    if text.is_empty() {
        return None;
    }
    if !input.revise.trim().is_empty() {
        return Some(format!(
            "[Write {}'s next message as a revision of the draft above. Change what this asks \
             for, keep everything else as it is, and write the whole message without mentioning \
             the draft: {text}]",
            input.char_name
        ));
    }
    let what = match &input.reply {
        Reply::Character => format!("{}'s next message", input.char_name),
        Reply::User => format!("{}'s next message", input.user_name),
        Reply::Continue { name, .. } if !name.is_empty() => {
            format!("the rest of {name}'s message")
        }
        Reply::Continue { .. } => "the rest of the message".to_string(),
        Reply::Text => "your answer".to_string(),
    };
    Some(format!(
        "[Direction for {what}. Follow it without mentioning it: {text}]"
    ))
}

/// One labeled piece of the prompt, for the inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub source: String,
    /// Who the piece speaks as, for chat-completion backends.
    #[serde(skip)]
    pub role: Role,
    pub text: String,
    pub tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Built {
    pub prompt: String,
    pub stop: Vec<String>,
    pub segments: Vec<Segment>,
    pub tokens: usize,
    /// History messages that did not fit, counted from the oldest.
    pub dropped: usize,
    /// The prompt as messages, when [`Input::chat`] is set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Message>,
    /// Chat variables after macros ran, when a macro changed them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vars: Option<std::collections::BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub globals: Option<std::collections::BTreeMap<String, String>>,
}

/// A quick token estimate for when the backend cannot count: about 3.5
/// bytes per token for English, rounded up so prompts err on the short side.
pub fn estimate_tokens(text: &str) -> usize {
    (text.len() * 2).div_ceil(7)
}

/// Fills a context template; see `Format::story`.
fn story_from(template: &str, input: &Input) -> String {
    let vars = [
        ("{{description}}", input.description.trim()),
        ("{{personality}}", input.personality.trim()),
        ("{{scenario}}", input.scenario.trim()),
        ("{{persona}}", input.persona.trim()),
    ];
    template
        .lines()
        .filter_map(|line| {
            let used: Vec<&&str> = vars
                .iter()
                .filter(|(k, _)| line.to_ascii_lowercase().contains(k))
                .map(|(_, v)| v)
                .collect();
            if !used.is_empty() && used.iter().all(|v| v.is_empty()) {
                return None;
            }
            let mut out = line.to_string();
            for (k, v) in vars {
                out = replace_ci(&out, k, v);
            }
            Some(out)
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn replace_ci(text: &str, pat: &str, with: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(p) = lower[at..].find(pat) {
        out.push_str(&text[at..at + p]);
        out.push_str(with);
        at += p + pat.len();
    }
    out.push_str(&text[at..]);
    out
}

fn story(input: &Input) -> String {
    if let Some(t) = &input.format.story {
        return story_from(t, input);
    }
    Field::ALL[1..]
        .iter()
        .map(|f| f.text(input))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The texts of `run` as one turn, with its label. The system prompt stands
/// apart, as in the built-in order. `None` when all of them are blank.
fn one_turn(run: &[Field], fields: &[(Field, String)]) -> Option<(String, String)> {
    let mut labels = Vec::new();
    let mut out = String::new();
    let mut last = None;
    for field in run {
        let text = fields.iter().find(|(f, _)| f == field).map(|(_, t)| t);
        let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        if let Some(last) = last {
            let apart = last == Field::SystemPrompt || *field == Field::SystemPrompt;
            out.push_str(if apart { "\n\n" } else { "\n" });
        }
        out.push_str(text);
        labels.push(field.label());
        last = Some(*field);
    }
    last.map(|_| (labels.join(", "), out))
}

fn example_blocks(examples: &str) -> Vec<String> {
    examples
        .split("<START>")
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_string)
        .collect()
}

/// Builds the prompt. `count` returns the token count of a piece of text.
pub fn build(input: &Input, count: &dyn Fn(&str) -> usize) -> Built {
    let f = &input.format;
    let mut random = dice(input.macros.seed);
    let ctx = std::cell::RefCell::new(macro_ctx(input, &mut random));
    let m = |t: &str| macros::expand(t, &mut ctx.borrow_mut());
    let budget = input.context_length.saturating_sub(input.max_tokens);

    let lore = |list: &[(String, String)], out: &mut Vec<Segment>| {
        for (source, text) in list {
            if !text.trim().is_empty() {
                let text = f.wrap(Role::System, "", &m(text), false);
                out.push(seg(
                    &format!("world info: {source}"),
                    Role::System,
                    text,
                    count,
                ));
            }
        }
    };
    let members = |out: &mut Vec<Segment>| {
        for (name, text) in &input.members {
            if !text.trim().is_empty() {
                let text = format!("{name}: {}", m(text).trim());
                out.push(seg(
                    &format!("member card: {name}"),
                    Role::System,
                    f.wrap(Role::System, "", &text, false),
                    count,
                ));
            }
        }
    };

    // Always kept: they can stand in for messages that are no longer there.
    let texts = |list: &[(String, String)], out: &mut Vec<Segment>| {
        for (source, text) in list {
            if !text.trim().is_empty() {
                let text = f.wrap(Role::System, "", &m(text), false);
                out.push(seg(source, Role::System, text, count));
            }
        }
    };

    // Fixed head, always kept: the system prompt and story, or what the
    // given order has before the history.
    let mut head: Vec<Segment> = Vec::new();
    // What the given order has after the history, kept as well.
    let mut after: Vec<Segment> = Vec::new();
    // Where the examples go: after the history or before it, and behind how
    // many segments there.
    let mut examples_at = None;
    if input.order.is_empty() {
        // Runs its macros first, so an entry before the card can use the
        // variables the card sets.
        let system = [m(&input.system_prompt), m(&story(input))]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        lore(&input.lore_before, &mut head);
        if !system.is_empty() {
            let text = f.wrap(Role::System, "", &system, false);
            head.push(seg("system prompt and card", Role::System, text, count));
        }
        members(&mut head);
        lore(&input.lore_after, &mut head);
    }
    // Their macros run first, so every other part can use the variables they
    // set, wherever it stands.
    let fields: Vec<(Field, String)> = Field::ALL
        .into_iter()
        .filter(|f| input.order.contains(&Piece::Field(*f)))
        .map(|f| (f, m(&f.text(input))))
        .collect();
    let mut past_history = false;
    let mut pieces = input.order.iter().peekable();
    while let Some(piece) = pieces.next() {
        let out = if past_history { &mut after } else { &mut head };
        match piece {
            Piece::Field(first) => {
                let mut run = vec![*first];
                while let Some(Piece::Field(next)) = pieces.peek() {
                    run.push(*next);
                    pieces.next();
                }
                if let Some((source, text)) = one_turn(&run, &fields) {
                    let text = f.wrap(Role::System, "", &text, false);
                    out.push(seg(&source, Role::System, text, count));
                }
            }
            Piece::Text { source, role, text } => {
                let text = m(text);
                if !text.trim().is_empty() {
                    out.push(seg(source, *role, f.wrap(*role, "", &text, false), count));
                }
            }
            Piece::LoreBefore => lore(&input.lore_before, out),
            Piece::LoreAfter => lore(&input.lore_after, out),
            Piece::Members => members(out),
            Piece::Examples => examples_at = Some((past_history, out.len())),
            Piece::Memories => texts(&input.memories, out),
            Piece::Summary => texts(&input.before_history, out),
            Piece::History => past_history = true,
        }
    }
    if !input.tools.trim().is_empty() {
        let text = f.wrap(Role::System, "", &input.tools, false);
        head.push(seg(TOOLS_SOURCE, Role::System, text, count));
    }
    if input.order.is_empty() {
        examples_at = Some((false, head.len()));
    }

    // The tail after the history: what the model continues from.
    let tail_text = match &input.reply {
        Reply::Character => f.open(Role::Character, &input.char_name),
        Reply::User => f.open(Role::User, &input.user_name),
        Reply::Continue { role, name, text } => f.resume(*role, name, &m(text)),
        Reply::Text => f.open(Role::Character, ""),
    };
    let mut tail = after;
    if input.order.is_empty() && !input.post_history.trim().is_empty() {
        let text = f.wrap(Role::System, "", &m(&input.post_history), false);
        tail.push(seg("post-history instructions", Role::System, text, count));
    }
    if let Some(text) = whose_turn(input) {
        let text = f.wrap(Role::System, "", &text, false);
        // Some chat APIs refuse a system message this late, and every group
        // reply has this one. As the user's it joins their newest message.
        // A preset can end with the start of the reply, which must stay last.
        let at = tail
            .iter()
            .rposition(|s| s.role != Role::Character)
            .map_or(0, |last| last + 1);
        tail.insert(at, seg(TURN_SOURCE, Role::User, text, count));
        if let Some((true, examples)) = &mut examples_at
            && *examples > at
        {
            *examples += 1;
        }
    }
    if let Some(text) = revised(input) {
        let text = f.wrap(Role::System, "", &m(&text), false);
        tail.push(seg(REVISE_SOURCE, Role::System, text, count));
    }
    if let Some(text) = instruction(input) {
        let text = f.wrap(Role::System, "", &m(&text), false);
        tail.push(seg(INSTRUCTION_SOURCE, Role::System, text, count));
    }
    for r in &input.request {
        if !r.content.trim().is_empty() {
            let text = f.wrap(r.role, "", &r.content, false);
            tail.push(seg(REQUEST_SOURCE, r.role, text, count));
        }
    }
    let reply_role = match &input.reply {
        Reply::Character | Reply::Text => Role::Character,
        Reply::User => Role::User,
        Reply::Continue { role, .. } => *role,
    };
    tail.push(seg("reply start", reply_role, tail_text, count));
    tail.extend(rounds(input, count));

    // What the given order does not have goes right before the history.
    let mut before: Vec<Segment> = Vec::new();
    if !input.order.contains(&Piece::Memories) {
        texts(&input.memories, &mut before);
    }
    if !input.order.contains(&Piece::Summary) {
        texts(&input.before_history, &mut before);
    }

    // Without text when its macros leave nothing.
    let injection = |i: &Injection| {
        let mut text = m(&i.text);
        if !text.trim().is_empty() {
            text = f.wrap(i.role, "", &text, false);
        } else {
            text.clear();
        }
        seg(&i.source, i.role, text, count)
    };
    // Those always kept, by index. Their room is taken before the history
    // gets any.
    let always: Vec<Option<Segment>> = input
        .injections
        .iter()
        .map(|i| (i.keep && !i.text.trim().is_empty()).then(|| injection(i)))
        .collect();

    let fixed: usize = head
        .iter()
        .chain(&before)
        .chain(&tail)
        .chain(always.iter().flatten())
        .map(|s| s.tokens)
        .sum();
    let mut room = budget.saturating_sub(fixed);

    // History, newest first, with injections at their depth. Injections are
    // counted with the message they sit next to.
    let mut kept: Vec<Segment> = Vec::new();
    let mut dropped = input.history.len();
    let continuing = matches!(input.reply, Reply::Continue { .. });
    let n = input.history.len();
    // Each with the room it still needs.
    let injected_at = |depth: usize| -> Vec<(Segment, usize)> {
        input
            .injections
            .iter()
            .zip(&always)
            .filter(|(i, _)| i.depth == depth && !i.text.trim().is_empty())
            .map(|(i, kept)| match kept {
                Some(s) => (s.clone(), 0),
                None => {
                    let s = injection(i);
                    let tokens = s.tokens;
                    (s, tokens)
                }
            })
            .filter(|(s, _)| !s.text.is_empty())
            .collect()
    };
    let mut pending: Vec<(Segment, usize)> = injected_at(0);
    let mut pulled = 0;
    let deepest = input.injections.iter().map(|i| i.depth).max().unwrap_or(0);
    for (i, turn) in input.history.iter().enumerate().rev() {
        let depth_after = n - 1 - i;
        if depth_after > pulled {
            pending.extend(injected_at(depth_after));
            pulled = depth_after;
        }
        let last = i + 1 == n && !continuing;
        let msg = seg(
            &format!("message {}", i + 1),
            turn.role,
            f.wrap(turn.role, &turn.name, &m(&turn.text), last),
            count,
        );
        let cost = msg.tokens + pending.iter().map(|(_, needs)| needs).sum::<usize>();
        if cost > room {
            break;
        }
        room -= cost;
        kept.extend(pending.drain(..).rev().map(|(s, _)| s));
        kept.push(msg);
        dropped = i;
    }
    // Injections deeper than the history that fits go right after the head,
    // deepest first, as long as they fit. Those always kept need no room.
    let deeper = (pulled + 1..=deepest).map(injected_at);
    for at_depth in std::iter::once(pending).chain(deeper) {
        let mut fits = Vec::new();
        for (s, needs) in at_depth {
            if needs <= room {
                room -= needs;
                fits.push(s);
            }
        }
        // `kept` is turned around as a whole below.
        kept.extend(fits.into_iter().rev());
    }
    kept.reverse();

    // Example dialogue fills what room is left, whole blocks only.
    let mut examples = Vec::new();
    let blocks = match examples_at {
        Some(_) => example_blocks(&input.examples),
        None => Vec::new(),
    };
    for block in blocks {
        let text = f.wrap(Role::System, "", &m(&block), false);
        let s = seg("example dialogue", Role::System, text, count);
        if s.tokens > room {
            break;
        }
        room -= s.tokens;
        examples.push(s);
    }
    if let Some((past_history, at)) = examples_at {
        let part = if past_history { &mut tail } else { &mut head };
        part.splice(at..at, examples);
    }

    let segments: Vec<Segment> = head
        .into_iter()
        .chain(before)
        .chain(kept)
        .chain(tail)
        .collect();
    let prompt: String = segments.iter().map(|s| s.text.as_str()).collect();
    let stop = match &input.reply {
        Reply::User => f.stop(&input.char_name, &input.user_name),
        // A line that starts with a name is part of the answer.
        Reply::Text => f.stop("", ""),
        _ => f.stop(&input.user_name, &input.char_name),
    };
    let messages = if input.chat {
        messages(&segments, input)
    } else {
        Vec::new()
    };
    let ctx = ctx.into_inner();
    Built {
        messages,
        tokens: segments.iter().map(|s| s.tokens).sum(),
        prompt,
        stop,
        segments,
        dropped,
        vars: ctx.vars_changed.then_some(ctx.vars),
        globals: ctx.globals_changed.then_some(ctx.globals),
    }
}

fn seg(source: &str, role: Role, text: String, count: &dyn Fn(&str) -> usize) -> Segment {
    Segment {
        source: source.to_string(),
        role,
        tokens: count(&text),
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_and_their_results_end_the_prompt() {
        let mut i = input(40);
        i.context_length = 700;
        let count = |t: &str| estimate_tokens(t);
        let plain = build(&i, &count);
        i.tools = "Call {{char}} tools.".into();
        i.rounds = vec![Round {
            said: " I roll.<tool_call>".into(),
            results: "nat 20 ".repeat(100),
            preset: false,
        }];
        let b = build(&i, &count);
        assert!(b.dropped > plain.dropped, "the history makes room");
        assert!(b.tokens + i.max_tokens <= i.context_length);
        assert!(b.prompt.contains("Call {{char}} tools."), "sent as written");
        let end = format!(
            "<|im_start|>assistant\nSera: I roll.<tool_call><|im_end|>\n<|im_start|>system\n{}<|im_end|>\n<|im_start|>assistant\nSera:",
            "nat 20 ".repeat(100).trim_end()
        );
        assert!(b.prompt.ends_with(&end), "{}", b.prompt);

        i.chat = true;
        i.format = Format::chat(false);
        let text = format!("{:?}", build(&i, &count).messages);
        assert!(!text.contains("tool") && !text.contains("nat 20"), "{text}");
    }

    fn input(history: usize) -> Input {
        Input {
            format: Format::chatml(),
            char_name: "Sera".into(),
            user_name: "Rin".into(),
            system_prompt: "You are {{char}}. Talk to {{user}}.".into(),
            description: "A guardian of the forest.".into(),
            scenario: "A clearing at dusk.".into(),
            persona: "A traveler.".into(),
            history: (0..history)
                .map(|i| Turn {
                    role: if i % 2 == 0 {
                        Role::Character
                    } else {
                        Role::User
                    },
                    name: if i % 2 == 0 { "Sera" } else { "Rin" }.into(),
                    text: format!("line {i}"),
                })
                .collect(),
            context_length: 4096,
            max_tokens: 256,
            macros: MacroEnv::default(),
            ..Input::default()
        }
    }

    fn piece(name: &str, role: Role, text: &str) -> Piece {
        Piece::Text {
            source: format!("preset: {name}"),
            role,
            text: text.into(),
        }
    }

    #[test]
    fn lore_before_the_card_sees_variables_the_card_sets() {
        let mut i = input(1);
        i.description = "{{setvar::mood::calm}}Tall.".into();
        i.lore_before = vec![("a".into(), "Mood is [{{getvar::mood}}].".into())];
        let b = build(&i, &estimate_tokens);
        assert!(b.prompt.contains("Mood is [calm]."), "{}", b.prompt);
        assert_eq!(b.segments[0].source, "world info: a");
    }

    #[test]
    fn texts_at_one_depth_keep_their_order_in_every_chat() {
        for history in [0, 2, 4, 5] {
            let mut i = input(history);
            for (text, depth, keep) in [
                ("one", 4, true),
                ("two", 4, false),
                ("deep", 6, true),
                ("three", 4, true),
            ] {
                i.injections.push(Injection {
                    source: text.into(),
                    text: text.into(),
                    depth,
                    role: Role::System,
                    keep,
                });
            }
            let b = build(&i, &estimate_tokens);
            let order: Vec<&str> = b
                .segments
                .iter()
                .map(|s| s.source.as_str())
                .filter(|s| ["one", "two", "three", "deep"].contains(s))
                .collect();
            assert_eq!(order, ["deep", "one", "two", "three"], "{history}");
        }
    }

    #[test]
    fn a_given_order_is_followed() {
        let mut i = input(2);
        i.examples = "<START>\nSera: Hm.".into();
        i.post_history = "Not from the preset.".into();
        i.lore_before = vec![("a".into(), "Lore A.".into())];
        i.lore_after = vec![("b".into(), "Lore B.".into())];
        i.members = vec![("Bo".into(), "A smith.".into())];
        i.before_history = vec![("summary".into(), "So far.".into())];
        i.tools = "Call tools.".into();
        i.instruction = "Be kind.".into();
        i.order = vec![
            piece("Main", Role::System, "Main {{char}}.{{setvar::x::7}}"),
            Piece::LoreAfter,
            Piece::Members,
            Piece::LoreBefore,
            piece("Empty", Role::User, "{{setvar::y::1}} "),
            Piece::History,
            piece("Style", Role::User, "Style {{getvar::x}}."),
            Piece::Examples,
            piece("Start", Role::Character, "Sure."),
        ];
        let b = build(&i, &estimate_tokens);
        let sources: Vec<&str> = b.segments.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            sources,
            [
                "preset: Main",
                "world info: b",
                "member card: Bo",
                "world info: a",
                "tools",
                "summary",
                "message 1",
                "message 2",
                "preset: Style",
                "example dialogue",
                "preset: Start",
                "instruction for this reply",
                "reply start"
            ]
        );
        assert!(
            b.prompt
                .contains("<|im_start|>system\nMain Sera.<|im_end|>")
        );
        assert!(b.prompt.contains("<|im_start|>user\nStyle 7.<|im_end|>"));
        assert!(!b.prompt.contains("guardian") && !b.prompt.contains("Not from"));

        i.chat = true;
        i.format = Format::chat(false);
        let m = build(&i, &estimate_tokens).messages;
        let roles: Vec<Role> = m.iter().map(|m| m.role).collect();
        use Role::{Character, System, User};
        assert_eq!(roles, [System, Character, User, System, Character, System]);
        assert_eq!(m[2].content, "line 1\n\nStyle 7.");
    }

    #[test]
    fn fields_next_to_each_other_are_one_turn_and_run_their_macros_first() {
        let mut i = input(2);
        i.system_prompt = "Mood {{getvar::mood}}. {{setvar::place::inn}}".into();
        i.description = "{{setvar::mood::calm}}Tall.".into();
        i.personality = "Shy.".into();
        i.memories = vec![("memory".into(), "At the {{getvar::place}}.".into())];
        i.before_history = vec![("summary".into(), "Felt {{getvar::mood}}.".into())];
        i.tools = "TOOLS".into();
        let all = [
            Field::Personality,
            Field::Description,
            Field::SystemPrompt,
            Field::Persona,
        ];
        i.order = vec![Piece::Summary, Piece::Memories];
        i.order.extend(all.map(Piece::Field));
        i.order
            .extend([Piece::History, Piece::Field(Field::Scenario)]);
        let b = build(&i, &estimate_tokens);
        let sources: Vec<&str> = b.segments.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            sources,
            [
                "summary",
                "memory",
                "personality, description, system prompt, persona",
                TOOLS_SOURCE,
                "message 1",
                "message 2",
                "scenario",
                "reply start",
            ]
        );
        assert!(b.segments[0].text.contains("Felt calm."));
        assert!(b.segments[1].text.contains("At the inn."));
        assert_eq!(
            b.segments[2].text,
            "<|im_start|>system\nSera's personality: Shy.\nTall.\n\nMood . \n\n\
             About Rin: A traveler.<|im_end|>\n"
        );
        assert!(b.segments[6].text.contains("Sera scenario: A clearing"));

        i.description = "{{setvar::mood::calm}}".into();
        i.personality = String::new();
        i.order = vec![Piece::Field(Field::Description), Piece::History];
        let b = build(&i, &estimate_tokens);
        let sources: Vec<&str> = b.segments.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            sources[..3],
            [TOOLS_SOURCE, "memory", "summary"],
            "no blank turn"
        );
    }

    #[test]
    fn a_given_order_is_kept_and_the_oldest_history_makes_room() {
        let mut i = input(200);
        i.context_length = 700;
        i.order = vec![
            piece("Main", Role::System, "Main."),
            Piece::History,
            piece("Long", Role::System, &"word ".repeat(150)),
        ];
        i.examples = "<START>\nSera: Hm.".into();
        i.injections.push(Injection {
            source: "preset: Deep".into(),
            text: "{{setvar::x::1}}".into(),
            depth: 1,
            role: Role::System,
            keep: true,
        });
        let b = build(&i, &estimate_tokens);
        assert!(b.dropped > 0 && b.tokens <= 700 - 256, "{}", b.tokens);
        assert!(b.prompt.contains("Main.") && b.prompt.contains("word word"));
        assert!(b.prompt.contains("line 199"));
        let has = |s: &str| b.segments.iter().any(|x| x.source == s);
        assert!(!has("example dialogue"), "the order has no place for it");
        assert!(!has("preset: Deep"), "its macros leave nothing");
    }

    #[test]
    fn chat_messages_by_role() {
        let mut i = input(3);
        i.format = Format::chat(false);
        i.chat = true;
        i.post_history = "Stay in character.".into();
        let b = build(&i, &estimate_tokens);
        let roles: Vec<Role> = b.messages.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            [
                Role::System,
                Role::Character,
                Role::User,
                Role::Character,
                Role::System
            ]
        );
        assert!(
            b.messages[0]
                .content
                .starts_with("You are Sera. Talk to Rin.")
        );
        assert_eq!(b.messages[1].content, "line 0");
        assert_eq!(b.messages[4].content, "Stay in character.");

        i.reply = Reply::Continue {
            role: Role::Character,
            name: "Sera".into(),
            text: "And then".into(),
        };
        let b = build(&i, &estimate_tokens);
        let last = b.messages.last().unwrap();
        assert_eq!(
            (last.role, last.content.as_str()),
            (Role::Character, "And then")
        );
        assert!(build(&input(1), &estimate_tokens).messages.is_empty());
    }

    #[test]
    fn whole_prompt_in_order() {
        let b = build(&input(2), &estimate_tokens);
        assert!(
            b.prompt
                .starts_with("<|im_start|>system\nYou are Sera. Talk to Rin.\n\nA guardian")
        );
        assert!(b.prompt.contains("About Rin: A traveler."));
        let first = b.prompt.find("line 0").unwrap();
        let second = b.prompt.find("line 1").unwrap();
        assert!(first < second);
        assert!(b.prompt.ends_with("<|im_start|>assistant\nSera:"));
        assert_eq!(b.dropped, 0);
        assert!(b.stop.contains(&"<|im_end|>".to_string()));
    }

    #[test]
    fn oldest_history_drops_first() {
        let mut i = input(200);
        i.context_length = 600;
        let b = build(&i, &estimate_tokens);
        assert!(b.dropped > 0);
        assert!(b.tokens <= 600 - 256, "{} tokens", b.tokens);
        assert!(b.prompt.contains("line 199"));
        assert!(!b.prompt.contains("line 0\n"));
    }

    #[test]
    fn injections_sit_at_their_depth() {
        let mut i = input(4);
        i.injections.push(Injection {
            source: "author's note".into(),
            text: "[Keep it short]".into(),
            depth: 1,
            role: Role::System,
            keep: false,
        });
        let b = build(&i, &estimate_tokens);
        let note = b.prompt.find("[Keep it short]").unwrap();
        assert!(b.prompt.find("line 2").unwrap() < note);
        assert!(note < b.prompt.find("line 3").unwrap());
        assert!(b.segments.iter().any(|s| s.source == "author's note"));
    }

    #[test]
    fn deep_injection_with_short_history_still_appears() {
        let mut i = input(1);
        i.injections.push(Injection {
            source: "author's note".into(),
            text: "[Deep]".into(),
            depth: 4,
            role: Role::System,
            keep: false,
        });
        let b = build(&i, &estimate_tokens);
        assert!(b.prompt.find("[Deep]").unwrap() < b.prompt.find("line 0").unwrap());
    }

    #[test]
    fn what_stands_in_for_messages_is_kept_at_any_depth() {
        let mut i = input(200);
        i.context_length = 600;
        for (text, keep) in [("[Scene]", true), ("[Note]", false)] {
            i.injections.push(Injection {
                source: "test".into(),
                text: format!("{text} {}", "word ".repeat(40)),
                depth: 150,
                role: Role::System,
                keep,
            });
        }
        let check = |i: &Input| {
            let b = build(i, &estimate_tokens);
            assert!(b.tokens <= 600 - 256, "{} tokens", b.tokens);
            assert!(!b.prompt.contains("[Note]"), "{}", b.prompt);
            assert_eq!(b.prompt.matches("[Scene]").count(), 1);
            assert!(b.prompt.find("[Scene]") < b.prompt.find("line 199"));
            b.dropped
        };
        let before = check(&i);
        // A tool call takes room from the history, not from the scene.
        i.rounds = vec![Round {
            said: " I roll.<tool_call>".into(),
            results: "nat 20 ".repeat(20),
            preset: false,
        }];
        assert!(check(&i) > before);
        // Where the history reaches, it sits at its depth.
        i.injections[0].depth = 1;
        let b = build(&i, &estimate_tokens);
        let at = b.prompt.find("[Scene]");
        assert!(b.prompt.find("line 198") < at && at < b.prompt.find("line 199"));
    }

    #[test]
    fn an_instruction_comes_last_and_survives_a_full_context() {
        let mut i = input(200);
        i.context_length = 600;
        i.post_history = "Stay in character.".into();
        i.instruction = "  {{char}} refuses. ".into();
        let b = build(&i, &estimate_tokens);
        let sources: Vec<&str> = b.segments.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            sources[sources.len() - 3..],
            [
                "post-history instructions",
                INSTRUCTION_SOURCE,
                "reply start"
            ]
        );
        assert!(b.dropped > 0 && b.tokens <= 600 - 256);
        assert!(
            b.prompt
                .contains("[Direction for Sera's next message. Follow it without mentioning it: Sera refuses.]"),
            "{}",
            b.prompt
        );
        assert!(b.prompt.ends_with("<|im_start|>assistant\nSera:"));

        i.instruction = " \n ".into();
        let b = build(&i, &estimate_tokens);
        assert!(b.segments.iter().all(|s| s.source != INSTRUCTION_SOURCE));
    }

    #[test]
    fn a_revision_ends_with_the_draft_and_what_to_change() {
        let mut i = input(200);
        i.context_length = 700;
        i.post_history = "Stay in character.".into();
        i.revise = "  She opens the gate.\n\n\"Come in.\" ".into();
        i.instruction = "Make her wary.".into();
        let b = build(&i, &estimate_tokens);
        let sources: Vec<&str> = b.segments.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            sources[sources.len() - 4..],
            [
                "post-history instructions",
                REVISE_SOURCE,
                INSTRUCTION_SOURCE,
                "reply start"
            ]
        );
        assert!(b.dropped > 0 && b.tokens <= 700 - 256);
        assert!(
            b.prompt
                .contains("message]\nShe opens the gate.\n\n\"Come in.\"\n[End"),
            "{}",
            b.prompt
        );
        assert!(b.prompt.contains("as a revision of the draft above."));
        assert!(b.prompt.contains(": Make her wary.]"));

        i.format = Format::chat(false);
        i.chat = true;
        let b = build(&i, &estimate_tokens);
        let last = b.messages.last().unwrap();
        assert_eq!(last.role, Role::System);
        assert!(last.content.contains("She opens the gate.") && last.content.contains("wary"));
    }

    #[test]
    fn an_instruction_names_who_writes() {
        let mut i = input(2);
        i.format = Format::chat(false);
        i.chat = true;
        i.instruction = "Be brief.".into();
        i.reply = Reply::User;
        let b = build(&i, &estimate_tokens);
        let last = b.messages.last().unwrap();
        assert_eq!(last.role, Role::System);
        assert!(
            last.content
                .starts_with("[Direction for Rin's next message.")
        );
        assert!(last.content.contains("Write Rin's next message"));

        i.reply = Reply::Continue {
            role: Role::Character,
            name: "Sera".into(),
            text: "And then".into(),
        };
        let b = build(&i, &estimate_tokens);
        let [.., direction, start] = b.messages.as_slice() else {
            panic!("{:?}", b.messages);
        };
        assert!(
            direction
                .content
                .contains("[Direction for the rest of Sera's message.")
        );
        assert_eq!(start.content, "And then");
    }

    #[test]
    fn a_group_prompt_says_whose_turn_it_is() {
        let mut i = input(2);
        let turn = |i: &Input| {
            let b = build(i, &estimate_tokens);
            let at = b.segments.iter().position(|s| s.source == TURN_SOURCE);
            at.map(|at| (b.segments[at].text.clone(), b.segments.len() - at))
        };
        assert_eq!(turn(&i), None, "a solo chat");
        i.others = vec!["Ann".into(), "Bo".into(), "Cy".into()];
        let (text, from_end) = turn(&i).unwrap();
        assert!(text.contains("What Ann, Bo or Cy said and did"), "{text}");
        assert!(text.contains("Write only Sera's next message.]"), "{text}");
        assert_eq!(from_end, 2, "right before the reply");
        let resumed = |role, name: &str| Reply::Continue {
            role,
            name: name.into(),
            text: "And".into(),
        };
        i.reply = resumed(Role::Character, "Dee");
        let (text, _) = turn(&i).unwrap();
        assert!(text.contains("Write only Dee's message, from where it stops"));
        for reply in [Reply::User, Reply::Text, resumed(Role::User, "Rin")] {
            i.reply = reply;
            assert_eq!(turn(&i), None);
        }
    }

    #[test]
    fn a_group_prompt_says_whom_the_user_answered() {
        let says = |turns: &[(&str, &str)]| {
            let mut i = input(0);
            i.others = vec!["Ann".into(), "Bo Marsh".into()];
            i.char_name = "Sera Marsh".into();
            i.unbroken = turns.len();
            i.history = turns
                .iter()
                .map(|(name, text)| Turn {
                    role: match *name {
                        "Rin" => Role::User,
                        "" => Role::System,
                        _ => Role::Character,
                    },
                    name: name.to_string(),
                    text: text.to_string(),
                })
                .collect();
            let text = whose_turn(&i).unwrap();
            let to = text.strip_prefix("[Unless Rin's last message says otherwise, it answers ")?;
            let (to, rest) = to.split_once(" and was not said to Sera Marsh. ").unwrap();
            // Nothing after it says so again without the condition (#1010).
            assert!(!rest.contains("not said to"), "{rest}");
            assert!(!rest.contains("heard"), "{rest}");
            assert!(rest.contains("Sera Marsh does not know what is whispered to someone else"));
            Some(to.to_string())
        };
        let ann = Some("Ann".to_string());
        assert_eq!(says(&[("Ann", "Hi."), ("Rin", "Hello.")]), ann);
        assert_eq!(says(&[("Ann", "Hi."), ("Rin", "Oh."), ("Rin", "Hi.")]), ann);
        let both = says(&[("Ann", "Hi."), ("Bo Marsh", "Hm."), ("Rin", "Hello.")]);
        assert_eq!(both.as_deref(), Some("Ann or Bo Marsh"));
        let shared = [("Ann", "Hi."), ("Rin", "Is Marsh your name?")];
        assert_eq!(says(&shared), ann, "both have that name");
        for none in [
            &[("Ann", "Hi."), ("Rin", "And you, sera?")][..],
            &[("Sera Marsh", "Hi."), ("Rin", "Hello.")],
            &[("Ann", "Hi."), ("Sera Marsh", "Hm."), ("Rin", "Hello.")],
            &[("Old name", "Hi."), ("Rin", "Hello.")],
            &[("Rin", "Hello."), ("Ann", "Hi.")],
            &[("", "Night falls."), ("Rin", "Hello.")],
            &[("Rin", "Hello.")],
            &[],
        ] {
            assert_eq!(says(none), None, "{none:?}");
        }
    }

    #[test]
    fn a_character_new_in_a_scene_is_told_who_is_there() {
        let mut i = input(0);
        i.others = vec!["Ann".into(), "Bo".into()];
        i.unbroken = 3;
        let turns = [
            (Role::Character, "Bo"),
            (Role::Character, "Ann"),
            (Role::User, "Rin"),
        ];
        i.history = turns
            .map(|(role, name)| Turn {
                role,
                name: name.into(),
                text: "Hm.".into(),
            })
            .into();
        let scene = |company: &str| {
            format!(
                "Unless Rin's last message says otherwise, Sera has come to where {company}, \
                 and is with them now. "
            )
        };
        let both = scene("Ann and Rin are");
        let text = whose_turn(&i).unwrap();
        assert!(text.contains(&format!("to Sera. {both}Sera does not know what is")));

        // Someone else may have written last, or nobody did, or they left.
        let alone = format!("[{}What", scene("Rin is"));
        let changes: [fn(&mut Input); 3] = [
            |i| i.unbroken = 1,
            |i| i.history.retain(|t| t.role == Role::User),
            |i| {
                i.others.remove(0);
            },
        ];
        for (n, change) in changes.iter().enumerate() {
            let mut i = i.clone();
            change(&mut i);
            assert!(whose_turn(&i).unwrap().starts_with(&alone), "change {n}");
        }
        // No message of the user to say otherwise.
        let mut greeted = i.clone();
        greeted.history.pop();
        let text = whose_turn(&greeted).unwrap();
        assert!(text.starts_with("[Sera has come to where Ann and Rin are, "));

        let changes: [fn(&mut Input); 4] = [
            |i| i.spoke_before = true,
            |i| i.shared_scenario = true,
            |i| i.scenario = " ".into(),
            |i| i.history.clear(),
        ];
        for (n, change) in changes.iter().enumerate() {
            let mut i = i.clone();
            change(&mut i);
            let text = whose_turn(&i).unwrap();
            assert!(!text.contains("has come to"), "change {n}");
            let same_place = text.contains("show otherwise, Sera is in the same place. ");
            assert_eq!(same_place, n < 3, "change {n}");
        }
    }

    #[test]
    fn nobody_is_named_as_answered_past_a_left_out_message() {
        let mut i = input(0);
        i.others = vec!["Ann".into(), "Bo".into()];
        let turn = |role, name: &str| Turn {
            role,
            name: name.into(),
            text: "Hm.".into(),
        };
        // Bo's message between the two of the user is hidden.
        i.history = vec![
            turn(Role::Character, "Ann"),
            turn(Role::User, "Rin"),
            turn(Role::User, "Rin"),
        ];
        i.unbroken = 1;
        assert!(!whose_turn(&i).unwrap().contains("answers"));
        i.unbroken = 3;
        assert!(whose_turn(&i).unwrap().contains("answers Ann"));
        i.others.push("Sera".into());
        assert_eq!(whose_turn(&i), None, "two members with one name");
    }

    #[test]
    fn a_presets_start_of_the_reply_stays_last_in_a_group() {
        let mut i = input(1);
        i.format = Format::chat(false);
        i.chat = true;
        i.others = vec!["Ann".into()];
        i.examples = "<START>\n{{char}}: Again".into();
        let text = |role, text: &str| Piece::Text {
            source: text.into(),
            role,
            text: text.into(),
        };
        i.order = vec![
            Piece::History,
            text(Role::System, "Late rule"),
            text(Role::Character, "Sure:"),
            Piece::Examples,
        ];
        let b = build(&i, &estimate_tokens);
        let sources: Vec<&str> = b.segments.iter().map(|s| s.source.as_str()).collect();
        assert_eq!(
            sources[1..],
            [
                "Late rule",
                TURN_SOURCE,
                "Sure:",
                "example dialogue",
                "reply start"
            ]
        );
        i.order.pop();
        let b = build(&i, &estimate_tokens);
        let last = b.messages.last().unwrap();
        assert_eq!(
            (last.role, last.content.as_str()),
            (Role::Character, "Sure:")
        );
    }

    #[test]
    fn a_card_scenario_is_background_in_a_group() {
        let mut i = input(1);
        let text = |i: &Input| build(i, &estimate_tokens).prompt;
        assert!(text(&i).contains("Sera scenario: A clearing"));
        i.others = vec!["Ann".into()];
        assert!(text(&i).contains("Sera's usual scenario, only as background"));
        i.shared_scenario = true;
        assert!(text(&i).contains("Sera scenario: A clearing"));
    }

    #[test]
    fn continue_and_impersonate() {
        let mut i = input(2);
        i.reply = Reply::Continue {
            role: Role::Character,
            name: "Sera".into(),
            text: "She smiled and".into(),
        };
        let b = build(&i, &estimate_tokens);
        assert!(b.prompt.ends_with("Sera: She smiled and"));
        i.reply = Reply::User;
        let b = build(&i, &estimate_tokens);
        assert!(b.prompt.ends_with("<|im_start|>user\nRin:"));
        assert!(b.stop.iter().any(|s| s.contains("Sera:")));
    }

    #[test]
    fn examples_fill_leftover_room() {
        let mut i = input(2);
        i.examples = "<START>\n{{user}}: Hi\n{{char}}: Hello\n<START>\n{{char}}: Again".into();
        let b = build(&i, &estimate_tokens);
        assert!(b.prompt.contains("Rin: Hi\nSera: Hello"));
        assert!(b.prompt.find("Again").unwrap() < b.prompt.find("line 0").unwrap());
    }
}

#[cfg(test)]
mod lore_tests {
    use super::*;

    #[test]
    fn world_info_sits_around_the_card() {
        let input = Input {
            char_name: "Sera".into(),
            user_name: "Rin".into(),
            system_prompt: "SYS".into(),
            lore_before: vec![("Book: A".into(), "Before {{char}}".into())],
            lore_after: vec![("Book: B".into(), "After".into())],
            context_length: 1000,
            max_tokens: 100,
            macros: MacroEnv::default(),
            ..Input::default()
        };
        let b = build(&input, &estimate_tokens);
        let p = &b.prompt;
        assert!(p.find("Before Sera").unwrap() < p.find("SYS").unwrap());
        assert!(p.find("SYS").unwrap() < p.find("After").unwrap());
        assert!(b.segments.iter().any(|s| s.source == "world info: Book: B"));
    }
}

#[cfg(test)]
mod story_tests {
    use super::*;

    #[test]
    fn context_template_drops_empty_lines() {
        let mut format = Format::chatml();
        format.story = Some(
            "{{Description}}\nTraits: {{personality}}\nSetting: {{scenario}}\n[{{user}}: {{persona}}]".into(),
        );
        let input = Input {
            format,
            char_name: "Sera".into(),
            user_name: "Rin".into(),
            system_prompt: String::new(),
            description: "{{char}} is a healer.".into(),
            personality: String::new(),
            scenario: "A forest.".into(),
            persona: "A traveler.".into(),
            examples: String::new(),
            post_history: String::new(),
            instruction: String::new(),
            revise: String::new(),
            request: Vec::new(),
            lore_before: vec![],
            lore_after: vec![],
            members: vec![],
            others: vec![],
            shared_scenario: false,
            spoke_before: false,
            before_history: vec![],
            memories: vec![],
            unbroken: 0,
            history: vec![],
            injections: vec![],
            reply: Reply::Character,
            context_length: 4096,
            max_tokens: 100,
            macros: MacroEnv::default(),
            chat: false,
            tools: String::new(),
            rounds: vec![],
            order: Vec::new(),
        };
        let built = build(&input, &estimate_tokens);
        assert!(
            built
                .prompt
                .contains("Sera is a healer.\nSetting: A forest.\n[Rin: A traveler.]"),
            "{}",
            built.prompt
        );
        assert!(!built.prompt.contains("Traits"));
    }
}

#[cfg(test)]
mod macro_tests {
    use super::*;

    #[test]
    fn macros_run_in_the_prompt_and_report_variable_changes() {
        let mut vars = std::collections::BTreeMap::new();
        vars.insert("visits".to_string(), "2".to_string());
        let input = Input {
            format: Format::plain(),
            char_name: "Sera".into(),
            user_name: "Rin".into(),
            system_prompt: "Today is {{weekday}}. Visit {{incvar::visits}}.".into(),
            description: "{{char}} rolls {{roll:1d1}}.".into(),
            personality: String::new(),
            scenario: String::new(),
            persona: String::new(),
            examples: String::new(),
            post_history: String::new(),
            instruction: String::new(),
            revise: String::new(),
            request: Vec::new(),
            lore_before: vec![],
            lore_after: vec![],
            members: vec![],
            others: vec![],
            shared_scenario: false,
            spoke_before: false,
            before_history: vec![],
            memories: vec![],
            unbroken: 0,
            history: vec![],
            injections: vec![],
            reply: Reply::Character,
            context_length: 4096,
            max_tokens: 100,
            macros: MacroEnv {
                clock: macros::Clock::from_unix(0, 0),
                seed: 42,
                pick_seed: 1,
                vars,
                globals: Default::default(),
            },
            chat: false,
            tools: String::new(),
            rounds: vec![],
            order: Vec::new(),
        };
        let built = build(&input, &estimate_tokens);
        assert!(
            built.prompt.contains("Today is Thursday. Visit 3."),
            "{}",
            built.prompt
        );
        assert!(built.prompt.contains("Sera rolls 1."));
        assert_eq!(built.vars.unwrap()["visits"], "3");
        assert!(built.globals.is_none());
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    fn message(role: Role, content: &str) -> Message {
        Message {
            role,
            content: content.into(),
        }
    }

    #[test]
    fn a_request_alone_is_sent_as_written() {
        let input = Input {
            format: Format::chatml(),
            char_name: "Sera".into(),
            user_name: "Rin".into(),
            reply: Reply::Text,
            request: vec![
                message(Role::System, "Review the card."),
                message(Role::User, "{{char}} greets {{user}}."),
            ],
            context_length: 4096,
            max_tokens: 100,
            ..Input::default()
        };
        let built = build(&input, &estimate_tokens);
        assert_eq!(
            built.prompt,
            "<|im_start|>system\nReview the card.<|im_end|>\n\
             <|im_start|>user\n{{char}} greets {{user}}.<|im_end|>\n\
             <|im_start|>assistant\n"
        );
        // An answer that starts a line with a name is not cut off there.
        assert!(built.stop.iter().all(|s| !s.contains("Rin")));
    }

    #[test]
    fn a_request_comes_after_the_history_and_is_never_dropped() {
        let input = Input {
            format: Format::chat(false),
            chat: true,
            char_name: "Sera".into(),
            user_name: "Rin".into(),
            unbroken: 0,
            history: vec![
                Turn {
                    role: Role::Character,
                    name: "Sera".into(),
                    text: "long ".repeat(400),
                },
                Turn {
                    role: Role::User,
                    name: "Rin".into(),
                    text: "Hi.".into(),
                },
            ],
            reply: Reply::Text,
            request: vec![message(Role::System, "List the objects in the scene.")],
            context_length: 200,
            max_tokens: 100,
            ..Input::default()
        };
        let built = build(&input, &estimate_tokens);
        assert_eq!(built.dropped, 1);
        let last = built.messages.last().unwrap();
        assert_eq!(
            (last.role, last.content.as_str()),
            (Role::System, "List the objects in the scene.")
        );
    }

    #[test]
    fn assistant_is_another_name_for_the_character_role() {
        let m: Message = serde_json::from_str(r#"{"role":"assistant","content":"x"}"#).unwrap();
        assert_eq!(m.role, Role::Character);
    }
}
