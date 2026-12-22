// SPDX-License-Identifier: AGPL-3.0-or-later
export default {
  branches: ["main"],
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
    "./plugin.mjs",
  ],
};
