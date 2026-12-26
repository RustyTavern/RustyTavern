# Card creator

Writes a character card with you and your model, then lets you try it before it is in your library (EXT-15). It comes with RustyTavern: an admin installs it in Settings, Extensions, and each user turns it on. After that, **Card creator** is a button in the character library.

## Making a card

| Step | What it is for |
|---|---|
| Idea | Say who you have in mind, in a sentence or more. Setting, tone, point of view and length are optional. **Ask me questions** lets the model ask about what is still open |
| Card | Every part of the card, with the model's new versions beside it. Use one, keep yours, write into the field, or say what should change and press **Redo** |
| Preview | The card as it is now, with token counts |
| Test chat | Talk to the character |
| Check | Missing parts, and contradictions the model finds |

- **Your text stays until you choose.** A new version never replaces anything by itself, and **Undo** brings back the text before the last choice.
- **Head-to-head** writes two versions per round. Pick the winner; in the next round a challenger tries to beat it.
- **Token counts** are estimates. "Sent with every message" is what the card costs in each prompt.
- **The test chat** stays in the draft. It is not in your chats or your library.
- **Save the card…** asks for a picture, then adds the character to the library or downloads a V3 PNG card. The draft stays, so you can go on and save again. That updates the character you saved before: its earlier version stays in the version history, and so do its picture, lorebook and other parts the draft does not have. If you deleted the character, saving makes a new one.
- **Closing the tab** loses nothing. Drafts are on the server, and so is a request that is still being written.
- A deleted draft can be restored for 30 days.
- On a wide screen, open the panel **Card preview** in split view to see the card while you write.

## How it works

`extensions/card-creator/main.js` is a sandboxed extension that uses only the SDK ([extensions.md](extensions.md)).

- A request to the model is written into the draft with a token before it is sent. The token is also in the name of the job. Whichever tab sees the answer files it, once; one that nobody finds after a minute is reported as lost.
- The model answers in plain text with a marker line before each part. An answer that cannot be read changes nothing and says so.
- Prompts are in the file next to the parts they ask for.
- Raise `version` in its `manifest.json` with every change.

Tests: `web/src/lib/ext/card-creator.test.ts` (reading answers), `e2e/tests/card-creator.spec.ts`, `crates/rt-server/src/tests/ext_cards.rs`.

The idea comes from card creators such as Character Creator and CharCardStudio. No code or prompts of theirs are used.
