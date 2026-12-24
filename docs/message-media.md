# Images and videos in messages

A message or greeting can link to images and videos:

| Written as | Shows as |
|---|---|
| `![A tavern](https://files.example/a.png)` | Image |
| `<img src="https://files.example/a.png" alt="A tavern" width="300">` | Image |
| `![Clip](https://files.example/a.mp4)` (also webm, mov, m4v, ogv) | Video player |
| `<video src="https://files.example/a.mp4"></video>`, or with `<source src="...">` inside | Video player |

The first time a site appears, the message has a button, **Show images and videos from files.example**. It allows that site for your account, on all your devices. Settings, Approved addresses lists the allowed sites and takes them back.

## What a site learns

- Nothing until you allow it.
- After that, your server downloads each file once and keeps it. The site sees your server's address, never a phone or browser, and does not learn when you read a message again.
- A model chooses the addresses in its replies, so it can put text in one (`https://files.example/a.png?what-you-said`). Only a site you allowed ever receives that. Allow sites you would trust with it.

## Limits

- Files up to 64 MB: PNG, JPEG, GIF, WebP, AVIF, MP4, WebM and Ogg. The server checks what the file is, not what it is called. SVG is refused, because it is a document.
- Only `https` on the open internet; `http` addresses are tried as `https`. Addresses on this computer or the local network also need an administrator's approval in Approved addresses.
- An address that redirects does not load. The message then links to it.
- Of an HTML tag only the address, `alt` or `title`, and `width` are used. Videos never start by themselves. All other HTML in a message is shown as text and never runs.

## Where the code is

`web/src/lib/chat/media.ts` (reading tags, the setting key), `web/src/lib/chat/markdown.ts` (drawing them), `crates/rt-server/src/media.rs` (`GET /api/media`), `crates/rt-store/src/remote_media.rs`. Allowed sites are user settings named `media.site.<scheme>.<port>.<host>`. The page's Content-Security-Policy still allows images and media only from the server itself.
