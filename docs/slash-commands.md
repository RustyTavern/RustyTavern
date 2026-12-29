# Slash commands and quick replies

Typed commands and buttons by the message box (UI-07). Inspired by SillyTavern's Quick Replies and STscript; the design and code are RustyTavern's own, and this is not an STscript interpreter.

## Commands

Type `/` in the message box to open the list, keep typing to filter it, and pick one or finish the name. Enter (or the Run button on a phone) runs it. A command does what the matching button does, through the same operation, so it is saved, synced and conflict-checked the same way.

| Command | Also | What it does |
|---|---|---|
| `/continue` | `/cont` | Continue the last reply. |
| `/regenerate` | `/regen` | Write the last reply again as a new swipe. |
| `/swipe [left\|right\|new\|number]` | | Show another swipe of the last reply. With nothing after it, the next one. |
| `/reply` | `/trigger` | Ask for a new reply without sending a message. |
| `/guide text` | | Ask for a new reply that follows this instruction. It is used once and is not added to the chat. |
| `/revise text` | | Write the last reply again with this change, starting from the text you see. It becomes a new swipe and the one you see stays. |
| `/impersonate [instruction]` | | Write my reply for me, into the message box, following the instruction if there is one. |
| `/stop` | | Stop the reply being written. With none, stop the grammar fixes in this chat. |
| `/persona [name]` | | Speak as this persona in this chat. With no name, go back to your default. |
| `/narrator text` | `/nar` | Send the text as the narrator. |
| `/system text` | `/sys` | Send the text as a system note. |
| `/send text` | | Send the text as you, even if it starts with a slash. |
| `/fix-grammar number\|from-to\|all [user]` | | Fix the grammar of these replies without writing them again. Add `user` to fix your own messages too. |
| `/help` | `/?` | Show the list. |

Several commands can run in a row: one per line, or with a `|` before the next slash (`/narrator Night falls. | /reply`). The whole line is checked first. If any part is not a command, or uses script syntax (variables, `{{macros}}`, named arguments, script blocks), nothing in it runs and the message box says why. An unknown command is never sent as a message.

### Fixing the grammar of many messages

`/fix-grammar 10-40` fixes the replies among messages 10 to 40, one after the other, with the settings in use in that tab. The number of a message is at the top right of it, counted from the first message of the chat. `/hide` and `/unhide` take the same numbers.

- Your own messages are left alone unless you add `user`. Hidden, empty and unfinished messages, and narrator and system text, are skipped. A notice at the end counts what was fixed, needed nothing, waits for you, was skipped or failed.
- One command takes at most 200 messages. A range outside the chat runs nothing. A service that wants a person to start each request (NovelAI) takes one message at a time.
- "Stop fixing" above the message box, or `/stop`, ends all of it. What was fixed stays fixed, and the old text is under "edited".

**Grammar fix limit** (Settings, Reply settings, Limits) says how much a fix may change before it waits for you to accept or reject it, from 0 to 100 percent of the words of each paragraph. It is rounded up to whole words, so a short paragraph can change a little more. 25 is the built-in value. It applies to every Fix grammar, and a command keeps the value it started with.

- Repaired spelling and endings do not count as changed words. Words that are only left out count four times, over the whole message.
- Below 100, a fix also waits when it changes a name, a number, a "not", formatting, links or paragraphs, when it adds to or cuts the end of a paragraph, or when many of its changes are in one place.
- At 100 every complete fix is saved. An answer that was cut off, has no marks around the text, is empty or lost a variable such as `{{user}}` is never used.

Extensions can add commands ([extensions.md](extensions.md)). They show in the same list and in `/help`. A built-in command always wins over one with its name.

The parser and runner are pure logic in `web/src/lib/chat/commands.ts`. The runner only calls a `CommandHost`, which the chat view fills with the functions behind its buttons.

## Quick replies

A quick reply is a button with a label and a text. Plain text is sent as a message (or put in the message box, if "Send right away" is off). Text that starts with `/` runs as a command line.

Buttons live at three levels and show together, widest first: everywhere, one character (or one group), one chat. Open the editor from the Edit button on the row, or from the message box menu.

Each button is one settings key, `quick_reply.<id>`, in the `user`, `character:<id>`, `group:<id>` or `chat:<id>` scope, saved with its revision. Two tabs that change different buttons both succeed; a stale change to the same button is a conflict, not an overwrite.

## SillyTavern Quick Reply sets

- `rustytavern import-st` reads every set in `QuickReplies/` into the "everywhere" level.
- The editor's "Import a SillyTavern set" takes one exported set file into the level that is open.

Every entry with text is kept as written. An entry whose script needs more than the built-in commands gets no button by the message box; it is listed in the editor, where you can change it to built-in commands or delete it. Importing the same set again adds only entries that are new and leaves the others, and any edits to them, alone. What does not carry over is listed in [interop.md](interop.md).
