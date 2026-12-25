// SPDX-License-Identifier: AGPL-3.0-or-later
// What a link to a settings page asks it to show. The page takes it and sets
// it back to null.

export const wanted = $state<{
  /** The preset to open on Presets. */
  preset: number | null;
  /** The place to pick on Reply settings and on Prompt, such as `preset:3`. */
  replies: string | null;
  prompt: string | null;
}>({ preset: null, replies: null, prompt: null });
