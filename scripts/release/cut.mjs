// SPDX-License-Identifier: AGPL-3.0-or-later
//
// First job of the Cut release workflow: works out the next version of a
// branch and commits it. That commit is what gets built, tested, merged and,
// last of all, tagged; nothing here makes a tag.
//
//   node scripts/release/cut.mjs <checkout> <branch> release|dry-run|version-only
//
// semantic-release runs in dry-run mode only, for the version and the notes:
// left to itself it tags before anything is built.
import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import semanticRelease from "semantic-release";
import { commitVersion, lastTag, nextPatch, problems } from "./cut-steps.mjs";

const [root, branch, mode] = process.argv.slice(2);
const { env } = process;
const run = (command, args, extra) =>
  execFileSync(command, args, { cwd: root, env: { ...env, ...extra }, encoding: "utf8" }).trim();
const git = (...args) => run("git", args);
const output = (values) => {
  for (const [key, value] of Object.entries(values)) {
    console.log(`${key}=${value}`);
    if (env.GITHUB_OUTPUT) appendFileSync(env.GITHUB_OUTPUT, `${key}=${value}\n`);
  }
};
const summary = (text) => {
  console.log(text);
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${text}\n`);
};

const found = problems(git, root, branch);
for (const problem of found) console.log(`::${mode === "release" ? "error" : "warning"}::${problem}`);
if (found.length && mode === "release") process.exit(1);

const result = await semanticRelease(
  {
    dryRun: true,
    branches: [branch],
    tagFormat: "v${version}",
    plugins: [
      [
        "@semantic-release/commit-analyzer",
        {
          preset: "conventionalcommits",
          // Before 1.0 a breaking change bumps the minor. Remove this rule to release 1.0.0.
          releaseRules: [{ breaking: true, release: "minor" }],
        },
      ],
      fileURLToPath(new URL("./notes.mjs", import.meta.url)),
    ],
  },
  // It reads the branch from the workflow's ref, which is always main.
  { cwd: root, env: { ...env, GITHUB_REF: `refs/heads/${branch}`, GITHUB_REF_NAME: branch } },
);

let version = result ? result.nextRelease.version : undefined;
let notes = result ? result.nextRelease.notes : "";
if (!version) {
  summary("Nothing to release: no `feat`, `fix`, `perf`, `revert` or breaking change since the last tag.");
  if (mode !== "dry-run") process.exit(mode === "release" ? 1 : 0);
  version = nextPatch((lastTag(git) ?? "v0.0.0").slice(1));
  notes = "";
  summary(`The dry run goes on as ${version}.`);
}
const tag = `v${version}`;
summary(`## ${tag} from ${branch}\n\n${notes}\n`);
if (mode === "version-only") process.exit(0);

const sha = commitVersion(git, root, version, notes);

if (mode === "dry-run") {
  // Not a branch: it starts no workflow and shows up nowhere. The last job deletes it.
  git("push", "-q", "origin", `${sha}:refs/dry-run/${env.GITHUB_RUN_ID}`);
  output({ sha, tag });
  process.exit(0);
}

const head = `release/${tag}`;
// Left by a cut that was never merged. Deleting it closes that pull request,
// so the new one gets its own CI run.
if (git("ls-remote", "origin", `refs/heads/${head}`)) git("push", "-q", "origin", "--delete", head);
git("push", "-q", "origin", `${sha}:refs/heads/${head}`);

// Not `feat`: this commit is merged on top of the tag, so it counts towards
// the release after this one.
const title = `chore(release): ${version}`;
const body = [
  `Releases ${tag} from \`${branch}\`. A draft until the owner runs Cut release in \`publish\` mode with run ID ${env.GITHUB_RUN_ID}, which merges it and then tags it.`,
  "Do not merge it by hand or squash it: the tag goes on this branch's own commit. Do not push to this branch; a new commit would not be the one that was built.",
  branch === "main" ? "" : "Add a `Closes #n` line for each issue in this release before it merges.",
].filter(Boolean).join("\n\n");
// A pull request opened with GITHUB_TOKEN gets no CI run, so it takes the release app's token.
if (env.RELEASE_TOKEN) {
  const pr = run("gh", ["pr", "create", "--draft", "--base", "main", "--head", head, "--title", title, "--body", body], {
    GH_TOKEN: env.RELEASE_TOKEN,
  });
  summary(`Draft pull request: ${pr}`);
} else {
  summary(
    `Open a draft pull request titled \`${title}\`: https://github.com/${env.GITHUB_REPOSITORY}/compare/main...${head}?expand=1`,
  );
}
output({ sha, tag });
