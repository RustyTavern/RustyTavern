# RustyTavern Feature List (draft v0.1)

What RustyTavern should do, where each idea comes from, and when. Design details are in `ARCHITECTURE.md`. Each row becomes a GitHub issue with the same ID.

Nothing here is copied code. "Inspired by" names where a feature idea was seen, so credit is clear.

## Priorities and milestones

| Priority | Meaning | Milestone |
|---|---|---|
| **P0** | Needed for the first usable version | M0 Foundation, M1 First usable |
| **P1** | Right after; part of the core promise | M2 Library and tags, M3 Memory |
| **P2** | Planned, after the core is solid | M4 Extensions and tools, Later |
| **P3** | Ideas; revisit when someone asks | Later |

Sources: **ST** SillyTavern, **VB** ST's Vibely branch, **RA** RisuAI, **AG** Agnai, **OT** Otaku, **LA** LettuceAI, **TT** TauriTavern, **KL** KoboldAI Lite, **OW** Open WebUI / LibreChat, **EXT** a popular ST extension (named), **OWN** the owner's plugins and PRs, **NEW** our own.

## 1. Chat

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| CHAT-01 | Send, edit, delete messages; edit any message inline | P0 | M1 | ST |
| CHAT-02 | Swipes (alternate replies), keep tool calls when swiping | P0 | M1 | ST, VB |
| CHAT-03 | Branches: branch from any message, switch branches, branch tree view | P0 | M1 | ST, OW, EXT Timelines |
| CHAT-04 | Continue, impersonate, regenerate, stop | P0 | M1 | ST |
| CHAT-05 | Multiple chats per character, chat list with search, rename, duplicate | P0 | M1 | ST |
| CHAT-06 | Personas with avatar, description, pronouns; quick switch from the input box | P0 | M1 | ST, EXT Quick Persona, EXT Pronouns |
| CHAT-07 | Markdown rendering, live markdown preview while typing | P0 | M1 | ST, OWN Live Markdown |
| CHAT-08 | Reasoning / thinking blocks, collapsible | P0 | M1 | ST |
| CHAT-09 | Unsent input saved per tab and device | P0 | M1 | NEW |
| CHAT-10 | Swipe manager: delete all but this swipe, preview and reroll earlier messages without losing later ones | P1 | M2 | EXT Echoes, EXT all-but-this-swipe, EXT deep-swipe |
| CHAT-11 | Chat folders and collections, per-character chat organization | P1 | M2 | EXT Chat Folders, EXT Chat Collections, EXT Too-Many-Chats |
| CHAT-12 | Full-text and semantic search across all chats | P1 | M2 | OW, NEW |
| CHAT-13 | Message collapse for long messages, bookmarks | P2 | Later | EXT Message Collapser, ST |
| CHAT-14 | Chat cleanup: find empty, tiny and duplicate chats and characters | P1 | M2 | OWN Chat Cleaner, EXT Duplicate Finder |
| CHAT-15 | Nicknames for characters and personas | P2 | Later | EXT Nicknames |
| CHAT-16 | Out-of-character questions to the model without polluting the chat | P2 | Later | EXT direct-ask |
| CHAT-17 | Idle / proactive messages from the character after inactivity | P3 | Later | EXT Idle, LA |

## 2. Group chats

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| GRP-01 | Group chats with several characters | P0 | M1 | ST, AG |
| GRP-02 | Turn order: natural, list, random, manual picker; send as a member | P0 | M1 | ST, EXT Group SendAs |
| GRP-03 | Per-member mute, talk frequency, card in prompt when not speaking | P0 | M1 | ST |
| GRP-04 | Convert a solo chat into a group, keeping history; members join and leave mid-chat | P0 | M1 | OWN request |
| GRP-05 | Group greetings and group scenario override | P1 | M2 | EXT Group Greetings, ST |
| GRP-06 | Narrator as a member | P2 | Later | RA, MemoryBooks narrator mode |
| GRP-07 | Members know only what they were there for: per member, the whole chat, only their messages, or those plus the summary | P1 | 0.2 | OWN request, inspired by TavernAI Multichat |
| GRP-08 | Pick who hears a message; the others only learn that something was whispered | P1 | 0.6 | OWN request |

## 3. Connections and generation

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| GEN-01 | Server-owned generation, tokens saved every 250 ms, survives disconnects | P0 | M1 | OWN Stream Keeper |
| GEN-02 | Generation queue per connection with reorder, cancel, bump; queue panel | P0 | M1 | OWN request |
| GEN-03 | One Connections list, no API-type split; backend probing for capabilities | P0 | M1 | OWN request |
| GEN-04 | KoboldCpp connection (text completion, samplers, token counting) | P0 | M1 | ST |
| GEN-05 | Ollama connection (native API, keep-alive, context size, no surprise reloads) | P0 | M1 | ST, OWN ollama-lore-server |
| GEN-06 | OpenAI-compatible, OpenRouter, Anthropic, Gemini, llama.cpp server | P1 | M2 | ST |
| GEN-07 | Connection profiles locked to character, group or chat | P1 | M2 | ST, EXT Character Locks |
| GEN-08 | Notifications when a reply finishes in another tab; unread markers; web push | P1 | M2 | EXT Push Notifications, EXT MYTURN |
| GEN-09 | Parameter randomizer, quick context-size buttons, custom sliders | P3 | Later | EXT Randomizer, EXT Quick Context, EXT Custom Sliders |
| GEN-10 | More backends: NovelAI, AI Horde, Mistral, DeepSeek, xAI, Groq, vLLM, TabbyAPI | P2 | Later | ST |
| GEN-11 | Token usage and cost stats per chat and connection | P2 | Later | EXT TokenUsage, ST stats |

## 4. Prompting and lore

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| PRM-01 | Prompt builder: system prompt, card fields, persona, history, author's note, depth injections | P0 | M1 | ST |
| PRM-02 | Instruct and context templates, auto-picked per model with override | P0 | M1 | ST |
| PRM-03 | Macros (`{{char}}`, `{{user}}`, random, roll, time, variables) | P0 | M1 | ST |
| PRM-04 | World Info / lorebooks: keywords, regex, recursion, depth, order, budget | P0 | M1 | ST |
| PRM-05 | Prompt inspector: see and edit the exact request before sending | P0 | M1 | EXT Prompt Inspector |
| PRM-06 | Presets (import ST presets), preset organization with sections and dropdowns | P1 | M2 | ST, EXT NemoPresetExt |
| PRM-07 | Regex scripts on input, output and prompt | P1 | M2 | ST |
| PRM-08 | Show which lore entries fired for each reply | P1 | M2 | EXT World Info Info |
| PRM-09 | Lorebook-level priority and locks per character, group, chat | P1 | M2 | EXT Lorebook Ordering, EXT World Info Locks |
| PRM-10 | AI lorebook helper: suggest new and updated entries from the chat | P2 | Later | EXT WorldInfo Recommender, EXT DynamicLore |
| PRM-11 | Model activates lore entries on demand through tool calls | P2 | Later | EXT WI Function Call |
| PRM-12 | Bulk move, copy and delete lore entries | P2 | Later | EXT WI Bulk Mover |
| PRM-13 | Stepped thinking (character plans before replying) | P3 | Later | EXT Stepped Thinking |
| PRM-14 | Output post-processing: slop filters, prose clean-up rules | P2 | Later | EXT recast, EXT redpen |

## 5. Reliability, storage and sync

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| SYS-01 | SQLite store with migrations and a single writer | P0 | M0 | NEW |
| SYS-02 | Op-based sync with revisions; stale clients rejected, never overwrite | P0 | M1 | OWN request |
| SYS-03 | Crash recovery: interrupted replies kept, queue restored | P0 | M1 | NEW |
| SYS-04 | Rotating snapshots, snapshot before migrations and bulk changes | P0 | M1 | NEW |
| SYS-05 | Trash with retention for deleted chats, characters, tags | P0 | M1 | NEW |
| SYS-06 | Tabs never unload; shared event connection across tabs | P0 | M1 | OWN request |
| SYS-07 | Offline queue for user messages on phones | P1 | M2 | NEW |
| SYS-08 | JSONL destination (log-fed, off by default), optionally into an ST folder | P1 | M2 | OWN request |
| SYS-09 | Content-hashed immutable image URLs, static APNG thumbnails | P0 | M1 | OWN PRs #6276, #6277 |
| SYS-10 | Settings and extension state saved per key, with retention for job state | P0 | M1 | OWN MemoryBooks PR #85 |

## 6. Character library

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| LIB-01 | Import PNG, APNG, JSON, CHARX (V1/V2/V3); export PNG | P0 | M0 | ST, RA |
| LIB-02 | Image/text split with content-hash dedupe | P0 | M0 | NEW |
| LIB-03 | Fast character list for thousands of cards: virtualized, filters, favorites, sort | P0 | M1 | ST, OWN PRs |
| LIB-04 | Character editor with all card fields, alternate greetings, embedded lorebook | P0 | M1 | ST |
| LIB-05 | Watched drop folder for copy-paste import | P1 | M2 | OWN request |
| LIB-06 | Card versions; chats pin a version, user setting to follow latest | P1 | M2 | OWN request |
| LIB-07 | Botbooru source: link, import, update check | P1 | M2 | OWN Botbooru Bridge |
| LIB-08 | Chub source: link, import, update check | P1 | M2 | ST, OWN request |
| LIB-09 | Import by URL (Botbooru, Chub, RisuRealm, generic card URL) | P1 | M2 | ST |
| LIB-10 | Import inbox with userscript button and "already have it" marks | P1 | M2 | OWN Botbooru Bridge |
| LIB-11 | Update watcher: weekly default, never under daily, notify only by default, field diff | P1 | M2 | OWN request |
| LIB-12 | Link an existing library to sources (match ids, then fuzzy, confirm in bulk) | P1 | M2 | OWN request |
| LIB-13 | Image archive: keep all by default, archive old versions to save space | P1 | M2 | OWN request |
| LIB-14 | Optional PNG library folder mirror | P2 | Later | OWN request |
| LIB-15 | Random character / random chat picker over the current filter | P1 | M2 | OWN Random Character |
| LIB-16 | Rich library browser: gallery view, creator pages, notes, collections | P2 | Later | EXT CharacterLibrary, EXT Another Character Library |
| LIB-17 | AI-assisted card creation and card review (find contradictions, missing fields); creation is EXT-15 | P2 | Later | EXT Character Creator, EXT CharacterTools, EXT CharCardStudio |
| LIB-18 | Per-user Botbooru / Chub sign-in (favorites, private cards) | P3 | Later | OWN request |
| LIB-19 | Character gallery (extra images per character) | P2 | Later | ST |

## 7. Tags

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| TAG-01 | Tags, folder tags, colors; tag filters in the library | P0 | M1 | ST |
| TAG-02 | Vocabulary modes: open, suggest (default), strict | P1 | M2 | OWN Tag Merger |
| TAG-03 | Merge and delete rules saved and re-applied on every import | P1 | M2 | OWN Tag Merger |
| TAG-04 | Suggestions: exact folding, plural pairs, embeddings, co-occurrence cannot-link, union-find | P1 | M2 | OWN Tag Merger |
| TAG-05 | Built-in embedding model (no setup); Ollama and OpenAI-compatible as options | P1 | M2 | OWN request |
| TAG-06 | Optional LLM verification of borderline pairs as a background job | P2 | Later | OWN Tag Merger |
| TAG-07 | Manual tools: find by text/regex, by example, rare tags; bulk merge/delete | P1 | M2 | OWN Tag Merger |
| TAG-08 | Import Tag Merger rules and ST `tag_map` | P1 | M2 | OWN |

## 8. Memory and story state

Memory features are inspired by **MemoryBooks by Aiko Hanasaki**, and by Message Summarize, Smart-Memory, character-memory, Horae and st-memory-enhancement. Own implementation.

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| MEM-01 | Memory books per chat, character or group; entries as lore with message ranges | P1 | M3 | EXT MemoryBooks |
| MEM-02 | Scene memory from a selected range, review before save | P1 | M3 | EXT MemoryBooks |
| MEM-03 | Automatic memories every N messages or on idle | P1 | M3 | EXT MemoryBooks, EXT Message Summarize |
| MEM-04 | Hide summarized messages from the prompt (rule, not a chat edit) | P1 | M3 | EXT MemoryBooks |
| MEM-05 | Catch-up over a long chat in ordered chunks | P1 | M3 | EXT MemoryBooks, OWN PR #84 |
| MEM-06 | Topical clips: one evolving entry about a topic | P2 | M3 | EXT MemoryBooks |
| MEM-07 | Consolidation tiers (scene to arc) | P2 | M3 | EXT MemoryBooks, EXT Smart-Memory |
| MEM-08 | Per-character structured memories (facts, relationships) | P2 | M3 | EXT character-memory, LA |
| MEM-09 | Trackers: state panels (location, time, outfit, stats, quests, inventory, relationships) updated per message | P2 | M3 | EXT RPG Companion, EXT SimTracker, EXT WTracker, EXT BlazeTracker, EXT story-tracker |
| MEM-10 | Memory jobs in the queue: resumable, cancelable, low priority | P1 | M3 | NEW |
| MEM-11 | Import MemoryBooks books and settings from ST | P1 | M3 | OWN request |

## 9. Story direction and assistance

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| AST-01 | Guided generation: instruct the next reply, impersonate with guidance, correct a reply | P1 | M3 | EXT Guided Generations |
| AST-02 | Suggested next actions / story choices | P2 | Later | EXT Roadway, EXT Pathweaver, dsh action cards |
| AST-03 | Translation of messages with an LLM | P2 | Later | EXT Magic Translation |
| AST-04 | Objectives / goals split into tasks | P3 | Later | EXT Objective |
| AST-05 | Audience reaction sidebar | P3 | Later | EXT EchoChamber |
| AST-06 | Interactive scenario cards (questions before start) | P3 | Later | EXT Custom Scenario |

## 10. Interface

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| UI-01 | Native desktop window from the single binary, tray icon | P0 | M1 | OWN request |
| UI-02 | In-app tabs, each a chat, kept alive when hidden | P0 | M1 | OWN request, EXT ProbablyTooManyTabs |
| UI-03 | Mobile-first web UI, installable PWA | P0 | M1 | OT, EXT mobilyze |
| UI-04 | Themes with CSS variables; import ST theme colors; fonts per element | P1 | M2 | ST, EXT TypefaceR |
| UI-05 | Dialogue coloring per character | P2 | Later | EXT Smart Dialogue Colorizer |
| UI-06 | Chat top bar with chat actions; avatar banners | P2 | Later | EXT Top Info Bar, EXT AvatarBanner |
| UI-07 | Slash commands and quick-reply buttons | P1 | M2 | ST Quick Replies, STscript |
| UI-08 | Keyboard shortcuts; Esc and back-button behavior on phones, where back goes from a settings page to the index of Settings | P1 | M2 | ST |
| UI-09 | Visual novel mode, expressions / sprites | P2 | Later | ST, RA, EXT SceneCast |
| UI-10 | Localization | P2 | Later | ST |
| UI-11 | Typing indicator | P1 | M1 | EXT Typing Indicator |

## 11. Media

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| MED-01 | Image attachments and vision models | P1 | M2 | ST |
| MED-02 | Image generation (Stable Diffusion / ComfyUI / OpenAI), inline and auto-illustrate | P2 | Later | ST, EXT sillyimages, EXT auto-illustrator |
| MED-03 | Text to speech (local and API) | P2 | Later | ST |
| MED-04 | Speech recognition in the input box | P3 | Later | EXT Speech Recognition |
| MED-05 | Background music and ambient sound | P3 | Later | EXT Dynamic Audio |
| MED-06 | LaTeX and Mermaid rendering | P3 | Later | EXT LaTeX, EXT Mermaid |

## 12. Extensions, tools and scripting

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| EXT-01 | UI extension SDK (TypeScript) | P2 | M4 | NEW |
| EXT-02 | WASM server extensions with declared, user-granted capabilities | P2 | M4 | NEW, VB |
| EXT-03 | Tool calling with per-tool permission; tool calls shown in messages | P2 | M4 | VB |
| EXT-04 | MCP servers and skills | P2 | M4 | VB |
| EXT-05 | Model asks the user questions mid-reply | P2 | M4 | VB |
| EXT-06 | Extension catalog with capability disclosure and updates | P2 | M4 | VB |
| EXT-07 | SillyTavern extensions Dice, Objective and WTracker run unmodified in sandboxed islands, with a tested list of what is supported (`docs/st-extensions.md`) | P2 | M4 | OWN request |
| EXT-08 | Scripting: variables, events, interactive HTML in messages | P3 | Later | EXT JS-Slash-Runner (Tavern Helper), EXT Script Events, RA triggers |
| EXT-09 | Web search tool | P3 | Later | EXT Web Search |

## 13. Interop and operations

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| OPS-01 | Multi-user with passwords; per-user data; auth required off localhost | P0 | M0 | ST, AG |
| OPS-02 | Import from ST: characters, chats, groups, World Info, personas, presets, tags | P0 | M0 | ST |
| OPS-03 | Export to ST formats | P0 | M1 | ST |
| OPS-04 | Headless server mode, Docker image | P0 | M1 | ST |
| OPS-05 | Release builds for Windows, macOS, Linux | P0 | M1 | TT |
| OPS-06 | HTTPS with own certificate; Tailscale / reverse proxy docs | P1 | M2 | ST |
| OPS-07 | Admin page: users, storage use, backups, jobs | P1 | M2 | ST |
| OPS-08 | Import from other frontends (RisuAI, Agnai) | P3 | Later | RA, AG |

## 14. Popular ST extensions reviewed

Star counts from GitHub on 2026-12-19. "Core" means the feature set is planned as built-in; the IDs show where.

| Extension | Stars | What it does | Plan |
|---|---|---|---|
| st-memory-enhancement (muyoou) | 1,577 | Long-term memory with tables | Core: MEM-01, MEM-09 |
| JS-Slash-Runner / Tavern Helper | 1,550 | Scripts and interactive HTML in chats | Later: EXT-08 |
| MemoryBooks (Aiko Hanasaki) | 343 | Scene memories as lorebook entries | Core: MEM-01 to MEM-07 |
| RPG Companion | 340 | Characters, quests, inventory tracking | Core: MEM-09 |
| Horae | 216 | Memory enhancement | Core: MEM-01 |
| Summaryception | 202 | Layered summaries | Core: MEM-07 |
| Character Creator | 190 | Create cards with an LLM | Later: LIB-17 |
| CharacterLibrary | 184 | Discover, organize, manage characters | Core: LIB-16 |
| Stepped Thinking | 174 | Character thinks before replying | Later: PRM-13 |
| Message Summarize | 172 | Per-message automatic summaries | Core: MEM-03 |
| WorldInfo Recommender | 139 | LLM-managed lorebook | Later: PRM-10 |
| Pathweaver | 134 | Turns story into an adventure with choices | Later: AST-02 |
| EchoChamber | 109 | Audience reactions | Idea: AST-05 |
| NemoPresetExt | 101 | Preset dropdowns and sections | Core: PRM-06 |
| Roadway | 84 | Story decision suggestions | Later: AST-02 |
| Smart-Memory | 83 | Multi-tier memory | Core: MEM-07 |
| character-memory | 79 | Structured character memories | Core: MEM-08 |
| recast post-processing | 75 | Prose post-processing | Later: PRM-14 |
| SimTracker | 65 | Visual tracker cards | Core: MEM-09 |
| WTracker | 48 | LLM stat tracking | Core: MEM-09 |
| Magic Translation | 38 | LLM translation | Later: AST-03 |
| Guided Generations | (official list) | Guide replies, impersonate, corrections | Core: AST-01 |
| Prompt Inspector | (official) | View and edit the prompt | Core: PRM-05 |
| World Info Info, Lorebook Ordering, WI Locks, Character Locks | (official, by Aiko Hanasaki) | Lore visibility and locks | Core: PRM-08, PRM-09, GEN-07 |
| ProbablyTooManyTabs | (official) | Tabbed workspace | Core: UI-02 |
| Chat Folders, Chat Collections | (official) | Chat organization | Core: CHAT-11 |
| Timelines | (official) | Chat timeline view | Core: CHAT-03 |
| Duplicate Finder | (official) | Similar characters | Core: CHAT-14 |
| Push Notifications, MYTURN, Typing Indicator | (official) | Reply status | Core: GEN-08, UI-11 |
| Group Greetings, Group SendAs | (official) | Group helpers | Core: GRP-02, GRP-05 |
| Quick Persona, Pronouns, Nicknames | (official) | Persona helpers | Core: CHAT-06, CHAT-15 |
| Echoes, all-but-this-swipe, deep-swipe | 11-15 | Swipe management | Core: CHAT-10 |
| Owner's: Stream Keeper, Tag Merger, Botbooru Bridge, Chat Cleaner, Live Markdown, Random Character | n/a | | Core: GEN-01, TAG-02..08, LIB-07/10, CHAT-14, CHAT-07, LIB-15 |

Not planned as core: emulators and games (EmulatorJS, Chess), Live2D and VRM models, Spotify, device control integrations. They fit the extension model instead.

## 15. Added from the TauriTavern review (2026-12-19)

TauriTavern keeps SillyTavern's frontend on a Rust backend. These ideas came from its docs, releases and issues. Ideas only, no code.

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| SYS-11 | Safe mode after repeated failed starts: disable extensions and custom CSS, restore a settings snapshot, keep replaced files | P1 | M2 | TT |
| SYS-12 | Move the data folder from the UI, with a resumable migration; portable mode | P2 | Later | TT |
| SYS-13 | Card and chat JSON round-trip keeps key order and unknown fields byte-for-byte where possible | P0 | M0 | TT issue #263 |
| SYS-14 | Performance CI that counts work (allocations, layouts, bytes sent) on heavy fixtures, against a committed baseline (2% threshold) and fixed budgets; the baseline only moves down unless raised in a reviewed PR | P0 | M1 | TT, OWN |
| SYS-15 | Per-origin approval for user-entered endpoints (custom URLs, proxies, MCP), SSRF protection, `Referrer-Policy: no-referrer` | P0 | M1 | TT issues #184, #350 |
| SYS-16 | Error hub: errors raised before the UI is ready are shown once it is; explicit error codes; "may have run" outcomes never retried | P1 | M1 | TT |
| CHAT-18 | Load non-current swipes and old message parts lazily | P1 | M1 | TT cold swipes |
| CHAT-19 | Incremental streaming render (only the changing paragraph re-renders) | P0 | M1 | TT v2.5.0 |
| CHAT-20 | Paged, read-only history API and message search (with CJK fallback) for memory and extensions | P1 | M3 | TT |
| CHAT-21 | Confirm or undo for edits in card and lore editors | P1 | M2 | TT issue #163 |
| GEN-12 | Explicit backend abort on cancel (KoboldCpp keeps generating after a disconnect) | P0 | M1 | TT issue #265 |
| GEN-13 | Model jobs that are not chat replies: with or without a chat, owned by a feature or an extension, kept until used (#566) | P1 | M4 | OWN |
| PRM-15 | Request inspector: each prompt segment labeled with its source and token count, diff against the last request, secrets redacted | P1 | M2 | TT |
| PRM-16 | Preset tool entries: declare tools, prefill a tool call, inject state as a tool result | P2 | M4 | TT |
| PRM-17 | Fast token estimation cached per chat | P0 | M1 | TT |
| PRM-18 | Set the order of the prompt's parts and switch parts off, for all chats, a connection profile or a preset, and save it as a preset | P1 | M4 | OWN |
| AST-07 | Revise the last reply with an instruction, starting from the current swipe including manual edits | P1 | M3 | TT `/fix` |
| AST-09 | Fix the grammar and punctuation of existing replies, one or several, without writing them again; the old text is kept, and a fix that changes more than your limit is shown as a diff to accept or reject; `/fix-grammar 10-40` does a range | P1 | M4 | OWN request |
| AST-08 | In-app assistant that answers how-to questions from the docs and can point at or operate the UI | P3 | Later | TT |
| MEM-12 | Recall earlier messages in a chat when their words come up again; by meaning later (#996) | P2 | M3 | TT |
| EXT-10 | Per-extension embedded storage: key-value, vectors, full-text | P2 | M4 | TT |
| EXT-11 | Resource budgets for heavy HTML/iframe message renderers (placeholders when over budget) | P2 | Later | TT, TT issue #476 |
| EXT-12 | Message renderer lifecycle contract so a virtualized chat list never breaks extensions | P2 | M4 | TT, TT issues #235, #341 |
| EXT-13 | Agent runs: sub-agents, run timeline, per-swipe workspace state, sandboxed script runtime for skills | P3 | Later | TT |
| EXT-14 | Skills carried by cards and presets, scoped global, preset or character | P3 | Later | TT |
| EXT-15 | Interactive card creator, built as a first-party extension (see section 17, #409; built, `docs/card-creator.md`) | P2 | 0.4 | OWN request, EXT Character Creator, EXT CharCardStudio |
| UI-12 | Mobile keyboard and viewport handling: apply keyboard height once, hide the input bar while editing, exact values for sliders | P0 | M1 | TT, TT issue #277 |
| UI-13 | Staged startup: shell first, heavy panels and extensions after ready | P1 | M1 | TT |
| UI-14 | Thumbnails keep transparency | P1 | M1 | TT issue #404 |
| MED-07 | Native share and save of images and files on phones | P2 | Later | TT |
| OPS-09 | Update channels (stable, canary) and a built-in updater | P2 | Later | TT, TT issue #384 |
| OPS-10 | Packages: WinGet, Homebrew, AUR, Flatpak, APT/RPM, Nix | P2 | Later | TT |
| OPS-11 | Native mobile apps (Android, iOS) | P3 | Later | TT |
| OPS-12 | Connect a phone by scanning a QR code (device token, no password typing) | P1 | M2 | TT LAN pairing |

## 16. Added from the owner's answers (2026-12-19)

| ID | Feature | P | M | Inspired by |
|---|---|---|---|---|
| SYS-17 | Settings scopes (user, connection, preset, character, chat, tab) saved per key with revisions; tabs never overwrite each other; queued generations keep the settings they were queued with | P0 | M1 | OWN request |
| UI-15 | Desktop shell with two engines (system webview, Servo) and a memory benchmark against Firefox to pick the default | P0 | M1 | OWN request |
| TAG-09 | Personal embedding adapter trained from accepted and rejected merges | P2 | M2 | OWN request |
| UI-16 | Shared `rt-client` crate (API types, op queue, events, settings, view models) used by every UI shell | P1 | M1 | OWN spike |
| UI-17 | Split view: two panes on wide screens, any tab docked beside another (#412) | P1 | M2 | OWN request |
| UI-18 | Settings with an index of pages in groups and a box that finds a setting by its name or help text; pages open next to the index (#761) | P1 | 0.5 | OWN request |
| UI-21 | Settings opens on the connection, preset and persona in use, changed in place; on a computer it also lists every setting changed from its default, with a Reset that can be undone (#892) | P1 | 0.5 | OWN request |
| OPS-13 | SillyTavern support as a bundled module behind one `Interop` interface, on by default, switchable off; RisuAI and Agnai use the same interface (#413) | P1 | M2 | OWN request |
| OPS-14 | Copy chosen characters and chats to another RustyTavern server, such as a phone, as a file or straight over the network (#545); pushing changes back and staying in sync come later | P1 | v0.3.0 | OWN request |
| OPS-15 | Use the desktop window with a RustyTavern server on another computer, with no server on this one; the address is asked for and changed in the app, or given with `--connect` (#727) | P1 | v0.4.0 | OWN request |

## 17. Extension candidates

Features planned as first-party extensions on the SDK (EXT-01, EXT-02) rather than core. They ship with the binary, can be turned off, and double as proof that the extension API can carry real features.

| ID | Extension | What it does | Why an extension |
|---|---|---|---|
| EXT-15 | Card creator | Interactive card building: a short interview (concept, tone, setting, POV), LLM drafts per field with accept, edit or regenerate, a live card preview with token counts, a test chat against the draft that is never saved to the library, and a review pass (contradictions, missing fields, LIB-17). Exports a normal V3 PNG card. Competitive in both senses (decided 2026-12-21): aims to match or beat the best existing creators, and has an optional head-to-head mode where two drafts compete and you pick the winner each round | Uses only public pieces (quiet prompts, card write, declarative panels), so it is a good first real test of the SDK |
| EXT-07 | SillyTavern extension compatibility (`st-compat`) | Runs ST UI extensions that stay inside a tested subset | It is JavaScript against an emulated ST surface; off by default (ARCHITECTURE.md section 10.4, `docs/st-extensions.md`) |
