# Code signing and privacy

**RustyTavern's builds are not code signed.** Windows and macOS warn you the first time you open one. Linux shows no warning. The page users read is [rustytavern.org/code-signing-policy/](https://rustytavern.org/code-signing-policy/).

## Checking a download

- Official builds are on the [Releases](https://github.com/RustyTavern/RustyTavern/releases) page. The release workflow builds them on GitHub from this repository, never on a developer's own computer.
- Each archive has a `.sha256` file next to it. If your file gives the same SHA-256, it is the file we published. It does not mean anyone audited the code.
- [Opening an unsigned build](../README.md#opening-an-unsigned-build) has the way past the warning.

## Privacy

RustyTavern runs on your own computer and sends nothing to the project. It has no telemetry, no crash reports, no account with us and no check for new versions of itself. Your chats, characters, settings and keys stay in your data folder.

The program contacts other servers only for features you set up or use. This is the full list, from the code of version 0.6.0. It matches [rustytavern.org/privacy/](https://rustytavern.org/privacy/), which is the page users read.

| Who | When | What they get |
|---|---|---|
| The model service you connect (a local KoboldCpp, llama.cpp or Ollama server, or a hosted service such as OpenAI-compatible APIs, Anthropic, Google Gemini, OpenRouter, NovelAI or AI Horde) | When a reply, summary or other model job runs, and when the connection is checked. | The prompt, which holds your messages and the character, and your key for that service. Its own privacy policy applies. A model on your own computer keeps all of it there. |
| Card sites: Chub, Botbooru, RisuRealm, or a link you paste | When you import by link. Cards linked to Chub, RisuRealm or a plain link are also checked for changes, once a week unless you change that or turn it off in Settings. Botbooru cards are checked only when you press the button. | Which card is asked for, and a `RustyTavern/<version>` user agent with the repository address. No account data. |
| Hugging Face (`huggingface.co`) | Once, when you first use search by meaning or tag matching. | A request for the matching model, about 130 MB, checked against a pinned SHA-256. It then runs on your computer. |
| GitHub, or the address an extension came from | When you browse the extension catalog or install from an address, and once a week for extensions you downloaded. | Which file is asked for. |
| Servers named by extensions, tools and MCP servers | Only after you turn one on and agree to what it asks for. | What that extension or tool sends. Its own policy applies. |
| Sites with images or videos in messages | Only after you allow that site. | The address of the picture. Your server loads it once, so the site does not see your phone or browser. |
| Another RustyTavern server of yours | When you copy chats to it or open it in the window. | The chats and characters you picked. |

Like any server you contact, each of these can see your server's internet address. The web client loads from your own server only.

Nothing else is transmitted. If that changes, this page and the privacy page change first. Change this list when a feature adds a server, and change the website's privacy page in the same release.

## Reporting a problem

If a download does not match its SHA-256, or looks wrong in another way, report it privately through the repository's **Security** tab ([SECURITY.md](../SECURITY.md)).
