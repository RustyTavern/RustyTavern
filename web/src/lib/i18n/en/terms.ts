// SPDX-License-Identifier: AGPL-3.0-or-later
// Words that name RustyTavern concepts (docs/i18n.md, Glossary). Kept apart so
// a decision about a term is one edit here.
//
//   branch: another line of replies inside the same chat.
//   copy:   a separate chat that starts with the same messages.
//   alternate reply: one of several replies at the same point (a "swipe" in
//           SillyTavern). Owner's pick, 12/20. Code, API fields and the /swipe
//           command keep the word swipe; only the visible label changes.
//           Every message that names one is in this group.

export const terms = {
  swipe: {
    previous: 'Previous alternate reply',
    next: 'Next alternate reply',
    new: 'New alternate reply',
    overview: 'Alternate replies',
    overviewAt: 'Alternate replies, {index} of {total} shown',
    number: 'Alternate reply {index}',
    shown: 'Shown',
    show: 'Show',
    keepOnly: 'Keep only this',
    keepOnlyHint: 'Remove every other alternate reply to this message',
    remove: 'Remove',
    removed: { one: 'Removed {count} alternate reply.', other: 'Removed {count} alternate replies.' },
    removedTitle: 'Removed',
    removedAt: 'Removed {when}',
    restore: 'Restore',
    images: { one: '{count} image', other: '{count} images' },
    empty: 'No text',
    keepMine: 'Keep mine as a new alternate reply',
    exportHint: 'The branch you are on, with every alternate reply',
    notReply: 'The last message is not a finished reply, so there is no alternate reply to show or write.',
    first: 'This is already the first alternate reply.',
    range: {
      one: 'The last reply has {count} alternate; pick a number from 1 to {count}.',
      other: 'The last reply has {count} alternates; pick a number from 1 to {count}.',
    },
    regenerateHelp: 'Write the last reply again as a new alternate reply.',
    reviseHelp: 'Write the last reply again with this change, as a new alternate reply. The one you see stays.',
    reviseHint: 'Written as a new alternate reply. This one stays.',
    commandUsage: '/swipe [left|right|new|number]',
    searchBadge: 'another alternate reply',
    searchBadgeHint: 'This text is in an alternate reply that is not the one shown',
    allSearched: 'Every alternate reply is searched.',
    commandHelp: 'Show another alternate reply in place of the last reply. With nothing after it, the next one.',
    keyHelp: 'Previous or next alternate reply; → past the last asks for a new one',
  },
} as const;
