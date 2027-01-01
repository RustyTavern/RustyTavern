# SillyTavern interop: what carries over and what does not

RustyTavern reads and writes SillyTavern's data formats; it does not run SillyTavern's code. This page is the one place for the limits of that. The web client does not repeat them: it shows what works and leaves out what does not.

## Turning SillyTavern support off

SillyTavern support is a bundled module, on by default. Settings, Files and SillyTavern, "SillyTavern support" turns it off for your account. While it is off:

- Every SillyTavern control is hidden: preset, World Info, Quick Reply, regex and theme imports, "Export for SillyTavern" on chats, presets and lorebooks, and the JSONL destination.
- The server answers its routes with `module_off` (HTTP 403), which says where to turn it back on, and `rustytavern import-st` refuses that account.
- The JSONL destination pauses without changing its own setting. Turning the module back on writes every chat changed in the meantime.
- Everything already imported stays and keeps working. PNG card import and export (`chara`/`ccv3`), card-embedded lorebooks and regex scripts, and RustyTavern's own chat JSON are core and work either way.

The setting is the user key `interop.sillytavern`: `false` is off, anything else (or no key) is on. The module's design is in ARCHITECTURE.md section 10.3; the code is `crates/rt-server/src/interop/`.

Nothing is dropped on import. Data RustyTavern cannot use yet is stored as it was written, so a later version can pick it up and an export gives it back.

## Memory books

- `GET /api/memory/books/{id}/export` writes a memory book as a World Info file: title, text, keywords, always on or by keyword, on or off, order, position, depth and role. In RustyTavern a memory is either at a depth or with the other memories in the prompt order. Before or after the card, as a file has it, is kept and exported again.
- What only RustyTavern has stays out: which messages a memory covers, its tier, what it was made from, its versions and the book's priority. In SillyTavern a memory therefore hides no messages.

### Books made with MemoryBooks

The [MemoryBooks](https://github.com/aikohanasaki/SillyTavern-MemoryBooks) extension by Aiko Hanasaki writes its memories into a World Info book. `import-st` turns them into memories. For a lorebook that is already in RustyTavern, Settings, World Info has "Turn into a memory book…" while it holds such entries. Both take a snapshot first and only read SillyTavern's files.

| Stored as | What it is | Becomes |
|---|---|---|
| `stmemorybooks` on an entry | The extension's mark, `true` | The entry is a memory |
| `comment`, `content`, `key` | World Info title, text and keywords | Title, text and keywords |
| `constant`, `disable`, `order` | World Info switches and order | Always on or by keyword, on or off, order |
| `position`, `depth`, `role` | World Info place | Place, depth and role |
| `STMB_chatId` | The chat file's name | Which chat the memory covers |
| `STMB_start`, `STMB_end` | First and last message of a scene, counted from 0 | The covered messages |
| `stmbSummaryTier` | 1 on an arc, more above it, missing on a scene | Tier, counted from 1, so an arc is 2 |
| `stmbSourceEntryUids` | On an arc or higher: the numbers of the entries it sums up | It covers what those cover |
| `[STMB Clip]` or `(STMB SidePrompt)` at the end of a title | A clip, or a tracker's text. Neither has the mark | Stays in the lorebook |
| `extension_settings.STMemoryBooks` in `settings.json` | The extension's settings | See Settings below |
| `moduleSettings.autoHideMode` in those settings | Which messages are hidden once a memory is made; `none` for none | See Settings below |

- **Which entries.** Only entries with the mark. The others stay in the lorebook, and so does a marked one that is empty or longer than a memory can be.
- **Where the book goes.** Where the lorebook is attached: a chat, a character or a group. A lorebook attached in several places gives each its own memory book, except where one of them would put the same memory in a prompt twice; the wider place gets it then. One attached to nothing goes to the chat its entries name, if they all name the same one. Otherwise attach it first.
- **Which messages.** The range is linked when one chat fits: the chat the entry names, among those that use the book, or the only one that uses it. An arc names no messages itself, so it covers those of its scenes, also scenes from an earlier import. If the chat or the range is not clear, or one of the scenes is missing, the memory keeps its text, covers nothing and hides nothing, and the report counts it.
- **Places.** Before the card, after the card and at a depth carry over. Any other place becomes after the card, and the report counts it.
- **Vectorized** entries go by their keywords.
- **What a memory has no field for**, such as secondary keywords, probability and recursion switches, is stored with it and not used. Copies of the memory keep it too.
- **The entries leave the lorebook** in the same write and can be put back from the trash.
- **Importing again** adds the entries that are new. A memory you changed or deleted stays as it is, also when its entry changed in SillyTavern. A lorebook you changed is not turned over by an import; use the button on its page.
- **Settings.** With the extension set to hide no messages, "memories hide the messages they cover" is turned off here, unless you set it yourself. The report names the other settings, never their values.

## Quick Reply sets

How to import them is in [slash-commands.md](slash-commands.md).

- Entries with plain text, and entries made only of [built-in commands](slash-commands.md#commands), work as buttons by the message box.
- RustyTavern is not an STscript interpreter. An entry that uses another command (`/setvar`, `/gen`, `/bgcol` and the like), variables, `{{macros}}` inside a command, named arguments (`key=value`) or script blocks (`{: :}`) gets no button. It is stored as written and listed in the quick reply editor with a "Not on the row" tag; hover the tag for the reason. Change its text to built-in commands and it becomes a button.
- Automatic triggers (run on startup, on a user or AI message, on chat change, on group member draft and the like) are stored with the entry and never acted on. Nothing in an imported set runs by itself.
- Typing a command that is not built in sends nothing; the message box says which command it did not know.

## Regex scripts

How they run is in [regex-scripts.md](regex-scripts.md).

- Patterns run on the Rust `regex` engine. Look-around (`(?=`, `(?<=`) and back-references (`\1`) are not supported; a script that uses them is left out of an import and listed with the reason.
- Scripts SillyTavern applies only to how a message looks ("Alter chat display"), or only to slash commands, World Info or reasoning, are imported with both "Your messages" and "Model replies" off. They are stored and listed, and run once you tick one of those.
- "Run on edit", minimum and maximum depth, and macros in the pattern ("Substitute regex") are stored with the script and not used.
- SillyTavern's list of characters whose card scripts were allowed is not read; allow them again on the character's page.
- Preset-scoped scripts are not imported.

## Extensions

Dice, Objective and WTracker run without changes, each in a sandbox. What they get, how they differ from SillyTavern and the full list of supported modules, events and `getContext()` fields are in [st-extensions.md](st-extensions.md). Other SillyTavern extensions do not run.

## Themes

What a theme is and how to import one is in [themes.md](themes.md).

- Seven colors carry over: `main_text_color`, `italics_text_color`, `quote_text_color`, `chat_tint_color` (the page), `blur_tint_color` (panels), `user_mes_blur_tint_color` and `border_color`. Colors with no field there (muted text, links, errors) come from the built-in dark or light theme and are moved toward the text color when they would be hard to read.
- See-through colors are made solid over the built-in theme.
- Everything else is ignored: underline, shadow and model message colors, blur, font scale, chat width, layout switches and `custom_css`, whose selectors are SillyTavern's own. The import lists each ignored field, and the file is stored whole with the theme.
- `import-st` does not read the `themes` folder; import the files you want one at a time.

## Presets

- Settings, Presets imports a preset file (sampler, instruct, context, system prompt, reasoning or chat completion); `import-st` brings in the preset folders. The kind is found from the file's fields, or picked by hand.
- The file is kept whole, fields RustyTavern has no control for included, and "Export for SillyTavern" gives it back with your edits. Fields named like a password, API key or secret are left out on import.
- Prompt sections in a chat completion preset are RustyTavern's own and are not in the export; the order and on/off state of the entries are, in SillyTavern's `prompt_order` for character id 100001 (or the first list when that one is missing).
- A chat completion preset can be picked for a chat, character or group, or as the active preset. Its entries that are on then make up the prompt, in their order and with their role, and take the place of RustyTavern's system prompt and card layout. An entry that is not in the list is not sent. If the list has no Chat History, the messages go at the end; if it is switched off, they are left out.
  - Used: the markers (World Info, description, personality, scenario, persona, dialogue examples, chat history), `personality_format`, `scenario_format`, `injection_position`, `injection_depth`, `injection_order`, `injection_trigger` and `forbid_overrides`. A card's own system prompt and post-history instructions replace Main and Post-History, with `{{original}}` for the preset's text. A system prompt set closer to the chat than the preset replaces Main.
  - Added by RustyTavern: tools, the memories and the summary right before the chat history, the author's note and World Info at a depth, and the direction for one reply at the end.
  - The Prompt order on the Prompt page is not used while such a preset is active. The cards of other group members go after the description, or before the chat history when the description has no place.
  - A reply fails with a message when the entries leave no room for the newest message. A continue may go without it when the text it goes on with takes that room and is at least as long.
  - Macros run in the order of the list, then in the entries set to a depth. A variable set in an entry at a depth is not there yet for the listed ones.
  - Not used: `wi_format`, `new_chat_prompt` and the other utility prompts, and macros RustyTavern does not know, which stay in the text. `{{trim}}` is filled in: it removes itself and the line breaks around it.
- The numbers of an active preset are used too, as the preset's own settings: they win over your defaults and the connection profile (unless that profile picks the preset), and the character, group, chat and tab win over them. A preset of your own that is exported has its prompt order and switches in its `rustytavern_preset` field. A value set for the preset in Reply settings wins over the file's, and the export keeps the file's.
  - Chat completion: `temperature`, `top_p`, `top_k`, `min_p`, `top_a`, `repetition_penalty`, `presence_penalty`, `frequency_penalty`, `seed`, `openai_max_context` and `openai_max_tokens`.
  - Text completion: the sampler values, `genamt` and `max_length`.
  - A value that means "off" (such as `top_k` 0 or `seed` -1) turns off a value set wider. OpenAI-compatible servers are sent it, because they can have defaults of their own. It is left out for Claude, Mistral, DeepSeek, xAI, Groq and Gemini (except `top_p` 1 on Gemini), where a value left out is off and some refuse the number. A `seed` below 0 means a random one and is left out for all of them.
  - Claude 4.7 and later refuse `temperature`, `top_p` and `top_k`, so they are not sent there. A model name RustyTavern does not recognize on a Claude connection gets none of them either. Claude 4.6 and earlier get a temperature of at most 1, and `top_p` only without a temperature.
  - OpenAI's own API gets `temperature`, `top_p` and the penalties only for GPT-3.5 and GPT-4 models. GPT-5.2 and GPT-5.4 get `temperature` and `top_p`, because they do not think unless asked. The other models refuse all of these while they think, so they, and names RustyTavern does not recognize, get only the `seed`. The model is not checked on any other address, such as Azure OpenAI: if a reply fails there because of a number, empty it on the Presets page or in Reply settings.
  - The same OpenAI models refuse stop sequences, GPT-5.2 and GPT-5.4 included, so RustyTavern sends them only to GPT-3.5 and GPT-4 models there. It ends the replies of the others itself where the other speaker's name starts a line. Grok models that think refuse them too, and their replies end the same way.
  - To keep a number from being sent, empty it on the Presets page. The export then leaves it out.
  - The context size is held to what the backend reports, and the reply length to half the context.
- The editor shows a preset's plain fields (text, numbers, switches). Nested fields other than the prompt list are kept and exported but not shown.

- RustyTavern's own presets (Settings, Presets) export to a file with their settings and tool entries, and import from it, also with SillyTavern support off. The file has a `rustytavern_preset` field. Settings that name things on one server, such as lorebooks, are left out. Tool entries are entries of the `prompts` list without text, so another program that reads the list has nothing to send for them.

## Chat files (.jsonl)

- "Also save my chats as SillyTavern .jsonl files" (Settings, Files and SillyTavern) writes a copy of each chat for tools that read SillyTavern chat files. The database stays the source of truth: files you edit in that folder are not read back.
- Files RustyTavern did not write are never overwritten. A chat whose file name is taken gets another name.
- "Export for SillyTavern (.jsonl)" in a chat's menu exports the branch you are on, with every swipe.
- A message's earlier versions from edits stay in RustyTavern. Both exports and the JSONL destination write what each message says now.
- Who hears a message of a group chat stays in RustyTavern. Both exports and the JSONL destination write the words of every message, and in a chat made from such a file everybody hears them all.
- Tool calls: the SillyTavern export and the JSONL destination write them to `extra.rustytavern_tools` of the message and of each swipe, and an import reads them back. SillyTavern ignores that field. Its own `tool_invocations` is not used, because SillyTavern leaves the text of a message that has it out of the prompt.
- Trackers: both exports and the JSONL destination write the state after each swipe to `extra.rustytavern_trackers`, by the names of the tracker and its fields (in RustyTavern's own JSON as `trackers` of the message), and what the trackers are to `chat_metadata.rustytavern_trackers`. An import of a .jsonl file reads them back, uses a tracker you have with the same name and fields or makes one, and leaves it off in the chat. `extra.rustytavern_trackers_by_hand` (`trackers_by_hand` in the JSON) lists the trackers whose state there only a person wrote, so the next update after an import still reads those messages. `extra.rustytavern_trackers_outdated` (`trackers_outdated` in the JSON) names the trackers whose model read the message before its text changed, each with what the model wrote, so the next update reads that message again and keeps what a person changed. `extra.rustytavern_trackers_changed` (`trackers_changed` in the JSON) does the same for a message whose text has not changed since the model read it, where a person changed values: they are still kept when that message is edited after an import. What a person had changed about a character that the model then dropped is not in the file: after an import, the next reading of that message starts with the character as it was before the message. Where the model changed a value after a person had, the file has only the newer one, as the person's: after an import, the next reading starts from that. SillyTavern ignores all five. What the WTracker extension stored is not turned into trackers.
- Fields of an imported message's `extra` that RustyTavern does not use come back unchanged in the SillyTavern export and the JSONL destination, on the swipe they came with. What a SillyTavern extension saved on a message in RustyTavern is written too. Three cases differ:
  - An edited message comes back without `display_text`, because SillyTavern would show that old text instead of the edit.
  - A swipe whose thinking text was changed comes back without the old `reasoning_...` fields.
  - A copy or branch made as a new chat has these fields only on the swipe that is shown.
- Images attached to messages stay out of SillyTavern exports and the JSONL destination: the message text is written without them. RustyTavern's own chat JSON keeps them as `image` parts holding the image's content hash.
- The Summarize extension's text (`extra.memory` on a message) becomes the chat's summary, covering through the newest message that carries one. Earlier texts are kept as versions. It applies only on a branch through that message. Importing again gives a chat that has no summary row one, and never replaces a summary that was written, edited or cleared in RustyTavern. The original `extra` stays on the message, so the SillyTavern export and the JSONL destination carry it (see below).

## The SillyTavern folder

`rustytavern import-st` only reads. It never writes to the SillyTavern folder; only the .jsonl copy above and the PNG folder mirror (Settings, Files and SillyTavern, "Card files") can, each only into the folder you set, and neither changes a file it did not write.
