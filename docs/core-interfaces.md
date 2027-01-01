# Core interfaces and code ownership

**Status: approved by the owner (2026-12-22).** It fixes the shapes that several 0.3 issues share, so each issue can be built without waiting for the others. The order of work is in [#568](https://github.com/RustyTavern/RustyTavern/issues/568).

## Why

- Nine 0.3 issues (#97 #187 #566 #22 #122 #124 #185 #121 #126) need to change one 455-line function, `prepare` in `rt-server/src/generate.rs`.
- Replaying all 230 merges on `main` as of 2026-12-22, 43 had conflicts. Most were in lists that every feature adds a line to (API types, the phone test list, string files), not in feature code. Two of the worst are already gone: the migration list and the i18n baseline.
- Two planned issues would each rebuild the `generations` table: #566 for job kinds, #122 for a job that waits on the user.

## Crates

One repository and one Cargo workspace. `rt-servo-host` keeps its own workspace, because Servo's SQLite cannot link next to ours.

| Crate | Owns | May depend on |
|---|---|---|
| `rt-core` | Domain types and rules, no I/O | nothing of ours |
| `rt-store` | SQLite, migrations, blobs, every change to a job or message row | `rt-core` |
| `rt-prompt` | Prompt parts to text and messages, no I/O | nothing of ours |
| `rt-gen` | Backend clients | nothing of ours |
| `rt-engine` (new) | The queue, running a job, gathering prompt parts | `rt-core` `rt-store` `rt-prompt` `rt-gen` |
| `rt-ext` (new, with #190) | Grants, extension storage, tools, MCP, WASM host | `rt-core` `rt-store` `rt-gen` |
| `rt-server` | HTTP routes, login, endpoint approval, startup | all of the above |
| `rt-client` | API types for the web client | `rt-core` |

`rt-interop`, `rt-library`, `rt-embed`, `rt-desktop` and `rt-perf` stay as they are. `rt-engine` never depends on axum or `rt-ext`. The `rt-memory` and `rt-tags` crates once sketched in `ARCHITECTURE.md` are dropped: their code is small and sits well in `rt-store`, `rt-core` and `rt-engine`.

Separate repositories were considered and rejected: a feature that crosses crates would need several pull requests and version bumps, and the shared shapes below would still have to be agreed first.

## 1. Engine and server

The engine asks the server for four things, through one trait:

```rust
pub trait Host: Send + Sync + 'static {
    /// The connection's target, after endpoint approval and address checks.
    fn target<'a>(&'a self, user: &'a User, c: &'a ConnectionView) -> BoxFuture<'a, Result<Target, JobError>>;
    /// Wakes the user's event streams after a committed write.
    fn notify(&self, user_id: i64);
    /// Text that server extensions add to a prompt; one that fails is left out.
    fn before_prompt(&self, ask: PromptAsk) -> BoxFuture<'_, Vec<ExtensionText>>;
    /// A reply ended, and hooks may wait for that.
    fn replied(&self);
}
```

`JobError` is a store error, a backend error, or a refusal with an `ErrorCode`, a sentence for the user and the facts the client needs. The server turns it into an `ApiError`. Endpoint approval stays in `rt-server`; the engine cannot reach an address any other way.

`rt_server::engine::of(&state)` gives the engine handle. The rules a queued job depends on live in the engine too, and the server's routes call them: which connection and preset a chat uses, which lorebooks and regex scripts apply, and the settings copied into a job (`request.rs`).

## 2. Jobs

A job is one row in `generations`. #566 rebuilt that table **once** (`rt-store/migrations/*_text_jobs.sql`), and no other 0.3 issue rebuilds it:

| Column | Change |
|---|---|
| `chat_id` | May be NULL, here and in `generation_requests` |
| `kind` | No `CHECK`. The engine knows the kinds; a job of an unknown kind ends with an error and never runs as a chat reply (today `GenKind::parse` falls back to `new`) |
| `status` | No `CHECK`. Adds `waiting`: the job needs the user's answer (#122, #124) |
| `owner` | New, `core:<feature>` or `ext:<id>`. The server sets it from the route; a client never names it |
| `label` | New, what the queue panel shows |
| `detail` | New, JSON for state only one kind needs, instead of new columns |
| `used_at` | New, set when the result was used |

The existing `summary_*`, `draft` and `auto_finish` columns stay.

**Where a job's text goes** is a property of its kind:

| Kind | Text goes to | Blocks another reply in the chat | Can be paused for a reply |
|---|---|---|---|
| `new` `swipe` `continue` | The message | Yes | No |
| `impersonate` | The message box | Yes | No |
| `summary` | A draft to review | No | Yes |
| `text` (new, #566) | The job row only | No | Only at background priority |

Card review (#75), the card creator (#409), quiet prompts (#126) and SDK model calls (#120) are all kind `text` with a different `owner`. None adds a kind.

Card review (LIB-17) keeps its state in `detail`: `{ character_id, missing, accepted, dismissed }`. `Generation.character_id` is read from it.

A grammar repair (AST-09, `core:grammar`) keeps `{ message_id, read, by_hand, limit, cut, changed, held }` there, `read` being the hash of the text the model got. `by_hand` is true for the only reply of its request until the job starts over: a service that wants a person to start each request (NovelAI) is sent no other. `limit` is the setting `grammar_limit` as it was when the job was queued (#989). The write that ends the job saves the answer as an edit of the reply, or ends the job as failed and changes nothing: when the reply on screen no longer has that text, when the answer was cut off, lacks the marks around the reply or is empty, or when it lost a variable such as `{{user}}`. A whole answer whose words, paragraphs or markup differ too much for that limit (`rt_core::grammar::compare`) is held (#988): the job ends as done and unused, with `held: { before, after, why }`, and the reply stays as it was. `GET /api/chats/{id}/grammar-fixes` lists those, `POST /api/grammar-fixes/{job}/accept` saves one as an edit if the reply still reads `before`, and `/api/generations/{job}/used` rejects it. A newer fix of the same text takes its place, and one nobody decides about goes after 30 days like any unused result. `POST /api/chats/{id}/grammar-fixes/stop` ends all that wait or run in a chat. `Generation.repair` is read from it.

**Text job request:** `{ op_id, chat_id?, connection_id?, context: "none" | "chat", messages: [{ role, content }], max_tokens?, samplers?, label, background }`. With `context: "chat"` the chat's normal prompt is built first and `messages` follow it. The `messages` are sent as written, without macros. There is no general endpoint: a core feature queues from its own route with `generate::queue_text`, an extension through `/api/ext/{id}/generate`, which checks its grant.

- Priority: replies 0, a text job someone is waiting for -1 (0 for a memory the user asked for, `with_replies`), background -10 (core rule 11).
- Reading: `GET /api/generations/{id}` as today, for the owner's user only. `POST /api/generations/{id}/used` with an `op_id` marks it used.
- After a restart a running text job is `interrupted` and keeps its partial text; whoever asked decides whether to ask again. An update of trackers (`core:tracker`, #94) or a grammar repair (`core:grammar`) is queued again instead.
- Cleanup: a used result goes after one day, an unused one after 30 days.

**What a request keeps.** The `request` JSON is written when the job is queued and never changes, so a job survives a restart and later edits. Its top-level keys: `settings`, `connection`, `prompt` (edited in the inspector), `speaker`, `instruction` (#97), `revise` (#187, `{ swipe_index, text }`), `shown_swipe` (#565), `text` (#566) and `summary_*`. Each issue adds its own key; none needs a migration.

## 3. Prompt parts

`prepare` becomes a short list of calls. Each part lives in its own file in `rt-engine/src/prompt/` and has the same shape:

```rust
/// Reads what the part needs, in the one read transaction all parts share.
pub fn load(c: &Connection, cx: &JobContext) -> rt_store::Result<Loaded>;
/// Adds it to the prompt. No I/O.
pub fn add(loaded: Loaded, cx: &PromptContext, input: &mut Input);
```

A part leaves out what it does not need: the author's note only has `add`. `add` may return what the inspector records or a later part needs, such as the lore entries that fired. `prepare` calls the parts in the order they depend on each other; where each one lands in the prompt is up to `rt_prompt::build`.

`rt_prompt::Input` gains fields; it never changes meaning of existing ones. Tests build it with `..Input::default()`, so a new field does not break other branches.

**Order in the prompt**, top to bottom, when the user set none. A new part takes its place here:

| Place | Part | Trimmed to fit | Issue |
|---|---|---|---|
| 1 | World Info before the card | No | |
| 2 | System prompt, card, scenario, persona | No | group scenario #22 |
| 3 | Other members' cards | No | |
| 4 | World Info after the card, then the tools for models without tool fields | No | #122 |
| 5 | Example dialogue | Yes, first | |
| 6 | Memories (#86) by their order, then the chat summary | No | #881 |
| 7 | History, with text at a depth between its messages | Oldest first | extension text #121 #126, tracker states #94 |
| 8 | Post-history instructions | No | |
| 9 | In a group, whose turn it is | No | #998 |
| 10 | The reply being revised | No | #187 |
| 11 | Instruction for this reply | No | #97 |
| 12 | Reply start | No | |
| 13 | What this reply wrote before its tool calls, the calls and their results, and the reply start again | No | #122 #185 |

Every part is its own labeled segment, so the inspector shows it without extra work. It also shows a prompt with no room for the newest message, with the reason in `does_not_fit`; a reply with that prompt fails and sends nothing (#862). Extensions add text only at place 7, with their name in the label.

**The user's order (#881).** The setting `prompt_parts_order` is a list of `{"part": "summary", "on": true}`, resolved like every other reply setting: all chats, connection profile, preset, character or group, chat; a profile comes after the preset when it picks that preset itself. The names are in `rt_core::prompt_parts` and cover places 1 to 8. The rules:

- `PartsOrder::read` gives every part once: unknown and repeated names are skipped, and a part that is missing is on and goes after the one it follows in the built-in order. So a new part needs only its place in `PARTS`, not a change to stored lists. A value that is no list is no order.
- `rt-engine/src/prompt/parts.rs` turns it into `Input::order` and leaves out what is switched off before anything is trimmed. Card fields next to each other are one system turn. The story layout of a prompt format is used only while no order is set.
- The tools text goes right before the history once an order is set, after a summary or memories that stand there. Places 9 to 13 stay last, and texts at a depth stay at their depth, also with the history off.
- A chat completion preset with prompt entries has its own order, and this setting is not used while it is active.
- A queued reply keeps the order it was queued with. Summaries and text jobs use the built-in order with every part on.
- With Summary off, automatic summaries pause, unless `summary_auto_when_off` is `true`. The page stores that answer together with the switch.

## 4. Guided replies and revisions (#97, #187)

- `instruction`: optional text on the generate and preview bodies, at most 4,000 characters, for every kind including `swipe`. It applies once and is never a chat message.
- The `Generation` view returns `instruction` (null when there was none), read from the job's request, so a retry from another device or after a reload asks for the same thing.
- A revision is `kind: "swipe"` with `revise: true`; `instruction` and `base_rev` are then required (400 without them). A swipe with an `instruction` and no `revise` is a guided regenerate. The preview takes `revise` too, without `base_rev`, because it writes nothing.
- In the queueing transaction the server checks `base_rev` (409 with the current message), then copies the shown swipe's text into the request's `revise` key.
- The original goes into the prompt as stored, without prompt-only regex scripts, so a revision does not lose text those scripts strip.
- A revision's reply limit is the larger of the max tokens setting and 1.25 times the original's estimated tokens, capped at half the context, so a long reply is not cut off.
- Stopping a swipe before it wrote anything returns to the swipe shown before it (#565). The index is stored in the request as `shown_swipe` when the job is queued, so this needs no migration and does not wait for #566.

## 5. Tools and questions (#122, #124, #185)

One reply can take several rounds. The loop is in `rt-engine`; which tools exist and whether they may run comes from `rt-ext` through a second trait the server connects:

```rust
pub trait Tools: Send + Sync + 'static {
    /// Name, description, parameters, label and what each call needs from
    /// the user: nothing, permission, or an answer.
    fn offered(&self, user_id: i64, chat_id: i64) -> BoxFuture<'_, Result<Vec<Offer>>>;
    /// `Done`, `Failed` (it did not happen) or `Unknown` (it may have).
    fn call(&self, call: ToolUse) -> BoxFuture<'_, ToolOutcome>;
}
```

A new tool implements `rt_ext::tools::Tool` and joins the `Toolbox` in `AppState`. Its permission is the user setting `tool.<name>`: `always`, `ask` or `off`. Unset is off, so an update never changes a prompt.

Tools that differ per user come from an `rt_ext::tools::Source`, joined with `Toolbox::with`: MCP servers (#123) and skills are two of them. A source answers from the database and never waits for another computer, because it is asked while a prompt is built. `Tool::fixed` gives a tool a permission that is no setting (`load_skill` is always allowed). See [mcp-and-skills.md](mcp-and-skills.md).

- Only a new reply or an alternate one may call tools. Continue, impersonate, revisions, summaries and text jobs do not.
- Each round builds the prompt again with the results at its end, so the history makes room. The newest message always stays: the results, and a preset's state, are shortened until it fits, and the reply ends with an error if it does not fit even then. The first request keeps to the same rule, with or without tools or a preset (#977). A prompt without messages is held to the context alone. A continue or a revision may go without the newest message before it only when the text it works on takes that room and is at least as long. A prompt edited in the inspector is sent as written. `tool_rounds` (5 by default, 20 at most) is the limit; the request after the last round tells the model to finish.
- OpenAI-compatible chat, Anthropic and Gemini use their own tool fields. KoboldCpp, Ollama, llama.cpp, text completion and AI Horde get the tools described in the prompt and answer with `<tool_call>` tags, which `rt_gen::tools` reads out of the text.
- A call gets two minutes. After a timeout, a crash or a stop it counts as `may_have_run`.

- `rt-gen` gets `TextRequest::tools` and `Chunk::ToolCall`. A backend that cannot call tools says so in its `Caps` (`tools: false`).
- Each call is a row in a new table `generation_steps` (`generation_id`, `round`, `call_id`, `tool`, `arguments`, `state`, `result`), written before the call runs. States: `asking`, `allowed`, `refused`, `running`, `done`, `failed`, `may_have_run`.
- After a restart a step that was `running` becomes `may_have_run` and is never retried. A `waiting` job stays `waiting`.
- A `waiting` job gives its connection slot back, so other chats go on. Its message stays `streaming`, so the `messages` table does not change.
- Calls and results are message parts of kind `tool_call` and `tool_result`, which the schema already allows.
- A question to the user (#124) is the built-in tool `ask_user` (`Tool::is_question`). Its call always waits and never runs: the user's words become the result, in the same write that moves it to `done`. Skipping it is `refused`. The question and its choices are read once, into `generation_steps.question` and the `tool_call` part, so clients never parse the model's arguments.
- A preset can bring tool entries (PRM-16, #185). Each is an entry of the preset's `prompts` with a `rustytavern_tool` object (`rt_core::preset_tools`): `declare` is a tool the preset answers with fixed text and macros, `state` is a call already answered when the reply starts, `call` is a call every reply starts with. The active preset's entries are copied into the job (`preset_tools`), so an edit does not change a queued reply. Declared tools and state run nothing and need no permission; a `call` runs the user's tool under that tool's permission and is left out while the tool is off. A tool of the user's keeps its name when a preset declares the same one. The calls a reply starts with are recorded as steps before the first request and do not use up a round; state is sent with every request and is not a step. Everywhere tools do not go (Continue, impersonate, revisions, jobs, backends without tools), neither do the entries.
- The text entries of a chat completion preset are copied into the job the same way (`preset_prompts`, `rt_core::preset_prompts`). `rt-engine` turns them into `Input::order`, which gives `rt_prompt::build` the order of the parts. Only replies get them: summaries and text jobs keep the built-in order.
- `POST /api/tools/calls/{step}/answer` takes `allow`, and `answer` for a question. The same answer again changes nothing; another one is a conflict.

## 6. Reading chats (#181)

`GET /api/chats/{id}/history?from=<message id>&dir=before|after&limit=<1..200>&head=<message id>&trashed=<bool>` returns `{ messages, next, prev, rev }`.

- Without `head` it reads the shown branch. `from` is left out of the page, so pages never overlap.
- Messages are oldest first in both directions. `prev` is the `from` for older messages (`dir=before`) and `next` the one for newer messages (`dir=after`); each is null when there are none.
- A `from` that was trashed since still works. One that is not on the branch is a 400.
- `rev` is the chat's revision. If it changed between two pages, the caller starts again or reads the event log.
- `rt-store` does it with `conversation::page`, which walks only the ids of the branch and loads one page of messages. Extensions and `st-compat` read chats only this way.
- `GET /api/search/messages` finds messages. Words come from the full-text index; Chinese, Japanese and Korean words of any length are looked for in the text itself.
- Both are described in `GET /api/openapi.json`.

## 7. The message row (#10, #187, #192, then #122, #126)

`MessageRow.svelte` draws a frame with fixed slots. A feature adds a file to a folder, whose default export is one entry; the files are found by the build, so there is no list to edit. The types are in `lib/chat/row.ts`:

| Slot | Folder | Entry |
|---|---|---|
| Actions | `lib/chat/actions/` | `{ id, order, label, icon, shown, run }`, each a function of the row |
| Header tags | `lib/chat/tags/` | `{ id, order, shown, text }` or a `component`; `panel` opens a panel under the header |
| Body | `lib/chat/parts/`, by part kind | `{ kind, order, component }` |
| Below the body | Renderers (#192) | `mount(el, m)`, `update(m)`, `unmount()` |

A renderer may be unmounted at any time and must rebuild from the message alone. #192 defines how extensions register one.

## 8. Lists every feature adds to

| List | Rule |
|---|---|
| Routes | Each area has `pub fn routes() -> Router<AppState>`; `lib.rs` only merges them |
| API types | One file per area in `rt-client/src/api/`, each with its own list of exported types |
| `types.gen.ts` | Generated and grouped by area. On a conflict, regenerate; never merge by hand |
| Phone layout tests | Tag the test `@phone`; no list in `playwright.config.ts` |

## Who owns what

One open pull request at a time per row. Rows can run side by side.

| Area | Files | 0.3 issues, in order |
|---|---|---|
| Job rows and queue | `rt-store/src/generations/`, `rt-engine/src/{queue,run}.rs` | #566, #122, #124 |
| Prompt parts | one file per part in `rt-engine/src/prompt/` | #97, #187, #22, #121, #126, #185: one file each |
| Swipes | `rt-store/src/conversation/swipes.rs` | #10, #187 |
| Chat reading | `rt-store/src/conversation/read.rs` | #181 |
| Chat list | `rt-store/src/conversation/list.rs` | #11 |
| Message row | the lists in section 7 | #10, #187, #192, #122 |
| Message box | `Composer.svelte`, `ChatView.svelte`, `chat.svelte.ts`, `lib/chat/commands.ts` | #555, #97, #55, #120 |
| Extensions | `rt-ext` | #190, #120, #121, #123, #125 |
| Backends | one file per backend in `rt-gen` | #33, then #122 |

## Getting there

Five pull requests that change no behavior, straight to `main`, before the steering work resumes:

1. Lists: routes per area, API types per area, the `@phone` tag.
2. Store: split `generations.rs` and `conversation.rs` into the files above.
3. Prompt: split `prepare` into parts, still inside `rt-server`.
4. Engine: move the queue, the runner and the parts into `rt-engine` behind `Host`.
5. Message row: actions, tags and parts as lists.

Each passes the existing tests without changing what they assert. The perf counts must not rise. `rust-hazard-audit` runs on 2, 3 and 4.
