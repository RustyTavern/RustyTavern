# Code signing policy

Windows release builds of RustyTavern are planned to be signed through the [SignPath Foundation](https://signpath.org/). **Signing is not active yet.** Until it is, every release is unsigned and the README explains how to open an unsigned build. This page is the policy that will apply once signing is turned on, and it is updated when it is.

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## What is signed

- The Windows executables and archives published on the [Releases](https://github.com/RustyTavern/RustyTavern/releases) page, built from this repository by the release workflow on GitHub Actions.
- Nothing built on a developer's machine is signed with the project certificate.
- Only RustyTavern's own binaries are signed. Third-party libraries compiled into them are signed as part of the binary, never with a separate project signature.
- The project does not sign macOS or Linux builds. macOS builds ship unsigned; Linux archives are verified with their `.sha256` files.

## Roles

RustyTavern is a one-person project, so one person holds every role.

| Role | Who | Responsibility |
|---|---|---|
| Authors | [Rihoj](https://github.com/Rihoj) and the contributors whose pull requests are merged | Write the code. |
| Reviewers | [Rihoj](https://github.com/Rihoj) | Review every pull request to `main`. Contributor pull requests need this review before merge. |
| Approvers | [Rihoj](https://github.com/Rihoj) | Approve each signing request in SignPath after checking that it came from a tagged release built by the release workflow. |

The GitHub account that holds these roles uses multi-factor authentication, as does the SignPath account. Pull requests from contributors, including AI-assisted ones, are merged only after the reviewer has read them and the required checks pass. Roles are added here before anyone else receives them.

## How a release is signed

1. A release is tagged from `main`. The release workflow builds from that tag on GitHub-hosted runners.
2. The workflow submits the built Windows files to SignPath. SignPath checks that the build came from this repository's workflow and records its origin.
3. The approver approves the request. The signed files are attached to the GitHub release next to their `.sha256` files.

A signature means the file was built from the tagged source in this repository and approved by the approver. It does not mean the project has been audited.

## Privacy

RustyTavern is self-hosted and sends nothing to the project or to any analytics service. It has no telemetry, crash reporting or automatic update check. Your chats, cards, settings and API keys stay in the data directory you chose.

The program contacts other hosts only when you ask it to. This is the full list, from the code:

- **Model backends you configure.** The server sends prompts to the address you enter for each connection: a local KoboldCpp, llama.cpp or Ollama server, or a hosted API such as OpenAI-compatible services, Anthropic or Google Gemini. What that host does with the prompt is governed by its own policy.
- **Card sources.** When you import a card by link, or when a linked card is checked for updates, the server requests it from the site named in the link (Botbooru, Chub, RisuRealm or any https address you paste). Botbooru cards are never checked automatically. Requests identify the program as `RustyTavern/<version>` with the repository address and carry no account data.
- **Embedding model download.** The first time tag suggestions are used, the server downloads a small embedding model from Hugging Face (`huggingface.co`) and checks it against a pinned SHA-256 hash. After that it runs on your CPU.
- **Web client.** The browser loads the client from your own server only.

Signing itself sends information only during the release process: the build and its metadata go to SignPath. No user data is involved. SignPath's own [privacy policy](https://signpath.org/privacy) applies to that service.

Nothing else is transmitted. If that changes, this page changes first.

## Reporting a problem

If you think a signed file is wrong, or a certificate has been misused, report it privately through the repository's **Security** tab ([SECURITY.md](../SECURITY.md)). A compromised or mistaken signature will be reported to SignPath so it can be revoked.
