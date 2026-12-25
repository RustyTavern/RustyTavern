// SPDX-License-Identifier: AGPL-3.0-or-later
// What a link to a settings page asks it to show. The page takes it and sets
// it back to null.

export const wanted = $state<{ preset: number | null }>({ preset: null });
