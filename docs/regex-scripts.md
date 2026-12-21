# Regex scripts

Find and replace rules that run on what you send, on what the model writes, or only on the prompt (PRM-07). Settings, Regex scripts.

Regex scripts are inspired by SillyTavern's regex extension. RustyTavern reads its scripts; the code is its own.

## Where a script runs, and what it changes

| Settings | Runs on | Changes stored text? |
|---|---|---|
| Your messages | What you send, before it is saved | Yes: the saved message is the replaced text |
| Model replies | The reply, when it ends, before the final text is saved | Yes: the saved reply is the replaced text |
| Your messages + Prompt only | Your messages in the copy of the history sent to the model | No |
| Model replies + Prompt only | The character's messages in the copy sent to the model | No |

- While a reply streams, the raw text is saved as usual; output scripts run once on the final text.
- An impersonated reply is your words, so scripts on your messages run on it.
- Messages you edit later are saved as you typed them.
- System and narrator messages are not touched.

The tests in `crates/rt-server/src/tests/regex_scripts.rs` and `crates/rt-server/src/tests/generation.rs` check each row.

## Order and scope

- Global scripts run first, then the character's, each list from top to bottom. The arrows on the page move a script.
- Character scripts run in that character's chats. In a group chat they run on the speaking character's replies and prompt; on what you send, only global scripts run, since a group has no single character.
- Each script is one settings key (`regex_script.<id>`) with its own revision, so two tabs editing different scripts never overwrite each other, and a save from a stale page is refused.

## Patterns

- JavaScript style: a pattern without slashes, and the flags `g` (every match, else only the first), `i`, `m` and `s`. `u` is accepted.
- Replacement: `$1` to `$99`, `$<name>`, `$&` and `{{match}}` for the whole match, `` $` `` and `$'`, `$$` for a dollar sign.
- "Remove from the match" takes strings out of the match and of each group before they are inserted.
- The Test box runs the script in the form on sample text, with the same bounds a chat uses. Nothing is saved.

## Bounds

Matching has no backtracking, so no pattern takes exponential time. A pattern is refused on save when it is invalid or compiles larger than 1 MB. Each run of a script stops when it passes 250 ms, 100,000 matches, 4 MB of input or 8 MB of output. A stopped script is skipped: the text stays as the scripts before it left it, the later scripts still run, and the server logs it. On a reply, the prompt inspector lists stopped scripts with the reason; on a sent message, the answer carries them in `regex_skipped`.

## Importing from SillyTavern

- `import-st` brings in the global scripts from `settings.json`. Running it again adds only new ones.
- On the page, "Import SillyTavern scripts" takes one exported script, a list, or `settings.json`, into the scope shown.
- Scripts embedded in a card (`extensions.regex_scripts`) are listed on the character's page and added to the character's scripts only when you press "Allow card scripts". Until then they never run.

What does not carry over is in [interop.md](interop.md#regex-scripts).
