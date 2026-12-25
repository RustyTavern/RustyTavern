# SillyTavern interop: what carries over and what does not

RustyTavern reads and writes SillyTavern's data formats; it does not run SillyTavern's code. This page is the one place for the limits of that. The web client does not repeat them: it shows what works and leaves out what does not.

## Turning SillyTavern support off

SillyTavern support is a bundled module, on by default. Settings, SillyTavern, "SillyTavern support" turns it off for your account. While it is off:

- Every SillyTavern control is hidden: preset, World Info, Quick Reply, regex and theme imports, "Export for SillyTavern" on chats, presets and lorebooks, and the JSONL destination.
- The server answers its routes with `module_off` (HTTP 403), which says where to turn it back on, and `rustytavern import-st` refuses that account.
- The JSONL destination pauses without changing its own setting. Turning the module back on writes every chat changed in the meantime.
- Everything already imported stays and keeps working. PNG card import and export (`chara`/`ccv3`), card-embedded lorebooks and regex scripts, and RustyTavern's own chat JSON are core and work either way.

The setting is the user key `interop.sillytavern`: `false` is off, anything else (or no key) is on. The module's design is in ARCHITECTURE.md section 10.3; the code is `crates/rt-server/src/interop/`.

Nothing is dropped on import. Data RustyTavern cannot use yet is stored as it was written, so a later version can pick it up and an export gives it back.

## Memory books

- `GET /api/memory/books/{id}/export` writes a memory book as a World Info file: title, text, keywords, always on or by keyword, on or off, order, position, depth and role.
- What only RustyTavern has stays out: which messages a memory covers, its tier, what it was made from, its versions and the book's priority. In SillyTavern a memory therefore hides no messages.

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
  - Added by RustyTavern: tools and the summary right before the chat history, the author's note and World Info at a depth, and the direction for one reply at the end.
  - A preset without a place for World Info still gets the memories, right before the chat history. The cards of other group members go after the description, or before the chat history when the description has no place.
  - A reply fails with a message when the entries leave no room for the newest message.
  - Macros run in the order of the list, then in the entries set to a depth. A variable set in an entry at a depth is not there yet for the listed ones.
  - Not used: the sampler values, reply length and context size, `wi_format`, `new_chat_prompt` and the other utility prompts, and macros RustyTavern does not know (such as `{{trim}}`), which stay in the text.
- The editor shows a preset's plain fields (text, numbers, switches). Nested fields other than the prompt list are kept and exported but not shown.

- RustyTavern's own presets (Settings, Generation and presets) export to a file with their settings and tool entries, and import from it, also with SillyTavern support off. The file has a `rustytavern_preset` field. Settings that name things on one server, such as lorebooks, are left out. Tool entries are entries of the `prompts` list without text, so another program that reads the list has nothing to send for them.

## Chat files (.jsonl)

- "Also save my chats as SillyTavern .jsonl files" (Settings) writes a copy of each chat for tools that read SillyTavern chat files. The database stays the source of truth: files you edit in that folder are not read back.
- Files RustyTavern did not write are never overwritten. A chat whose file name is taken gets another name.
- "Export for SillyTavern (.jsonl)" in a chat's menu exports the branch you are on, with every swipe.
- A message's earlier versions from edits stay in RustyTavern. Both exports and the JSONL destination write what each message says now.
- Tool calls: the SillyTavern export and the JSONL destination write them to `extra.rustytavern_tools` of the message and of each swipe, and an import reads them back. SillyTavern ignores that field. Its own `tool_invocations` is not used, because SillyTavern leaves the text of a message that has it out of the prompt.
- Images attached to messages stay out of SillyTavern exports and the JSONL destination: the message text is written without them. RustyTavern's own chat JSON keeps them as `image` parts holding the image's content hash.
- The Summarize extension's text (`extra.memory` on a message) becomes the chat's summary, covering through the newest message that carries one. Earlier texts are kept as versions. It applies only on a branch through that message. Importing again gives a chat that has no summary row one, and never replaces a summary that was written, edited or cleared in RustyTavern. The original `extra` stays on the message, so export carries it unchanged.

## The SillyTavern folder

`rustytavern import-st` only reads. It never writes to the SillyTavern folder; only the .jsonl copy above and the PNG folder mirror (Settings, "Card files") can, each only into the folder you set, and neither changes a file it did not write.
