# Thread brief template

A brief for a task thread is two lines. Everything else is in `CLAUDE.md` and the skills.

```
Issue #<n>. Follow CLAUDE.md and the issue-to-pr skill.
```

Add a line only when it applies:

- **Model:** `claude-sonnet-5-5` for routine work (tests, docs, small fixes, mechanical moves). Omit for storage, sync and generation work, which keeps the project default.
- **Base:** "Base branch release/0.3-steering." when the issue belongs to a release branch (`CLAUDE.md`).
- **Sequencing:** "Start after PR #<n> merges" when another open PR touches the same area.
- **Files to avoid:** paths another open PR is changing, to prevent conflicts.

<!-- Throwaway line for the pr-target test. Not to be merged. -->
