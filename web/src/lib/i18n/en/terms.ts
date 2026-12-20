// SPDX-License-Identifier: AGPL-3.0-or-later
// Words that name RustyTavern concepts (docs/i18n.md, Glossary). Kept apart so
// a decision about a term is one edit here.
//
//   branch: another line of replies inside the same chat.
//   copy:   a separate chat that starts with the same messages.
//   swipe:  one of several alternate replies at the same point. The visible
//           label is still open; the /swipe command keeps its name either way.

export const terms = {
  swipe: {
    previous: 'Previous swipe',
    next: 'Next swipe',
    new: 'New swipe',
  },
} as const;
