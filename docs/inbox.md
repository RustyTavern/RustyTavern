# Import inbox

The inbox takes cards from a card site while you browse and imports them on the server, with no RustyTavern tab open. It is inspired by the owner's Botbooru Bridge plugin for SillyTavern.

## Set up

1. In RustyTavern, make an inbox token: `POST /api/inbox/token` (the Library screen will have a button for this). The token is shown once. Making a new one replaces the old one.
2. Install a userscript manager (Tampermonkey or Violentmonkey). Then open `http://<your server>/rustytavern-inbox.user.js` to install the script.
3. From the script's menu, set the RustyTavern address (default `http://127.0.0.1:8800`) and paste the token.

On a card page on Botbooru, Chub or RisuRealm, a "Send to RustyTavern" button appears. The script also adds a "have" mark next to card links that are already in your library.

## How it works

- The script sends only the card's link. The server downloads the card with the same paced, identified client as "import by link". A card you already have is not downloaded again.
- Queued cards are kept in SQLite, so a restart does not lose them. Cards that a stopped server was importing go back in the queue.
- Each user can have at most 500 cards waiting. Finished items are kept for 30 days.
- Botbooru cards are only fetched when you click. Nothing on Botbooru is fetched in the background (ARCHITECTURE.md 11.2).

## API

The routes below take the token in `x-rt-inbox-token`. A web page cannot send that header cross-site, and the server answers no CORS preflight, so the header also guards against cross-site requests.

| Route | Body | Answer |
| --- | --- | --- |
| `POST /api/inbox/add` | `{url, card?}` (card: the file in base64, when the script downloaded it itself) | the item: `{id, status, character_id, message, ...}` |
| `GET /api/inbox/items/{id}` | | the item |
| `POST /api/inbox/have` | `{urls}` (at most 1000) | `{have: [{url, character_id}]}` |

`status` is `queued`, `importing`, `imported`, `existing` or `failed`. The app itself uses `GET /api/inbox` (recent items and when the token was made) and `POST /api/inbox/token`.
