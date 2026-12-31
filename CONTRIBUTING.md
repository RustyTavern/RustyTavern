# Contributing

RustyTavern does not accept outside pull requests yet: they are closed without review until this file says otherwise. Bug reports and feature ideas are welcome as issues; use the templates.

## Reporting a bug

Say what you did, what you expected and what happened, and include the version or commit, your OS, the model backend, and the server log around the error. Never paste API keys, and leave out card or chat text you would not want public.

## When contributions open

- **Developer Certificate of Origin.** Every commit carries a `Signed-off-by:` line certifying the [DCO 1.1](https://developercertificate.org/) (`git commit -s`). There is no CLA.
- **License.** By opening a pull request you agree that your contribution is licensed under AGPL-3.0-or-later with the additional permission in [NOTICE](NOTICE) (MIT OR Apache-2.0 under `sdk/`), the same terms as the rest of the project. Each new source file starts with an SPDX header.
- **Written from scratch.** Do not copy code, prompts or presets from SillyTavern or other frontends. Reading and writing their formats is fine.
- **Commits and branches.** PR titles follow [Conventional Commits](https://www.conventionalcommits.org/), branches follow [Conventional Branch](https://conventionalbranch.org/) (`feat/group-chat`, `fix/scroll-jump`). CI checks both. Pull requests are squash merged, so the title becomes the commit.
- **Before a PR:** read `ARCHITECTURE.md` (the core rules at the top of `CLAUDE.md` are the short version), then run:

  ```
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  npm --prefix web run check
  cargo run -p rt-perf --release -- check
  ```

  [docs/development.md](docs/development.md) covers setup, scratch data and the working rules.

- **Style.** Plain, concise sentences in docs, commits and UI text, and no em dashes. PR descriptions use the template: Why, What, How to test.
