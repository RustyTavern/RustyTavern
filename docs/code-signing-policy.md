# Code signing policy

**Signing has not started. Every build published so far is unsigned.** This policy applies from the first signed release. The application to the [SignPath Foundation](https://signpath.org/) has been submitted and is waiting for their answer. This page and the live pages [rustytavern.org/code-signing-policy/](https://rustytavern.org/code-signing-policy/) and [rustytavern.org/privacy/](https://rustytavern.org/privacy/) say when signing starts. Until then the README explains how to open an unsigned build.

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## What will be signed

- The Windows programs of RustyTavern published on the [Releases](https://github.com/RustyTavern/RustyTavern/releases) page, built from this repository by the release workflow on GitHub.
- Only RustyTavern's own programs. Files from other projects that come in the archive keep the signature of their maker, or none.
- Nothing built on a developer's own computer.
- macOS and Linux builds stay unsigned. Check them with the SHA-256 on the download page.

## Team roles

RustyTavern is a one-person project, so one person holds every role. A name is added here before anyone else gets one.

| Role | Who | What they do |
|---|---|---|
| Committers | [Rihoj](https://github.com/Rihoj) | May change the source code. |
| Reviewers | [Rihoj](https://github.com/Rihoj) | Reviews every change proposed by someone else before it is merged. |
| Approvers | [Rihoj](https://github.com/Rihoj) | Approves each release for signing, by hand. |

The GitHub account and the SignPath account that hold these roles use multi-factor authentication. Pull requests from others, including AI-assisted ones, are merged only after the reviewer has read them and the required checks pass.

## How a release will be signed

1. A release is tagged from `main`. The release workflow builds from that tag on GitHub-hosted runners.
2. The workflow submits the built Windows files to SignPath, which records where the build came from.
3. The approver approves the request. The signed files are attached to the GitHub release next to their `.sha256` files.

A signature means the file was built from the public source by the release workflow, and that the approver agreed to sign that release. Windows will show SignPath Foundation as the publisher, because the certificate is theirs. It does not mean anyone audited the code.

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

Signing sends information only during the release process: the build and its metadata go to SignPath. No user data is involved. SignPath's own [privacy policy](https://signpath.org/privacy) applies to that service.

Nothing else is transmitted. If that changes, this page and the privacy page change first. Change this list when a feature adds a server, and change the website's privacy page in the same release.

## Reporting a problem

If a signed file looks wrong, or you think the certificate was misused, report it privately through the repository's **Security** tab ([SECURITY.md](../SECURITY.md)). You can also write to SignPath at support@signpath.io. A mistaken or misused certificate will be reported to SignPath so it can be revoked.
