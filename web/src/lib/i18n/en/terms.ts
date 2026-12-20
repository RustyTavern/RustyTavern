// SPDX-License-Identifier: AGPL-3.0-or-later
// Words that name RustyTavern concepts (docs/i18n.md, Glossary). Kept apart so
// a decision about a term is one edit here.
//
//   branch: another line of replies inside the same chat.
//   copy:   a separate chat that starts with the same messages.
//   swipe:  one of several alternate replies at the same point. The visible
//           label is still open; the /swipe command keeps its name either way.
//           Every message that names a swipe is in this group, so the choice
//           stays one edit.

export const terms = {
  swipe: {
    previous: 'Previous swipe',
    next: 'Next swipe',
    new: 'New swipe',
    keepMine: 'Keep mine as a new swipe',
    exportHint: 'The branch you are on, with every swipe',
    notReply: 'The last message is not a finished reply, so there is nothing to swipe or write again.',
    first: 'This is already the first swipe.',
    range: {
      one: 'The last reply has {count} swipe; pick a number from 1 to {count}.',
      other: 'The last reply has {count} swipes; pick a number from 1 to {count}.',
    },
    regenerateHelp: 'Write the last reply again as a new swipe.',
    commandUsage: '/swipe [left|right|new|number]',
    searchBadge: 'another swipe',
    searchBadgeHint: 'This text is in a swipe that is not the one shown',
    allSearched: 'Every swipe is searched.',
    commandHelp: 'Show another swipe of the last reply. With nothing after it, the next one.',
  },
} as const;
