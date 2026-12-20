// SPDX-License-Identifier: AGPL-3.0-or-later
// Searching messages across chats.

export const search = {
  placeholderWords: 'Words, "a phrase", -leave out',
  placeholderMeaning: 'Describe what happened',
  label: 'Search messages',
  searching: 'Searching…',
  submit: 'Search',
  inChat: 'In this chat: {title}',
  inCharacter: 'In chats with {name}',
  clearScope: 'Search all chats',
  allChats: 'All chats',
  by: 'Search by',
  words: 'Words',
  meaning: 'Meaning',
  meaningOffHint: 'Turn on search by meaning below first',
  nothing: 'Nothing found.',
  nothingHere: 'Nothing found here.',
  stillPreparing: 'Messages are still being prepared for search by meaning ({pct}% done).',
  chatN: 'Chat {id}',
  scoreHint: 'How close in meaning',
  more: 'More results',
  help: 'Words match the start of words: {example} finds dragon. Put a phrase in quotes, and a minus before a word to leave it out.',
  helpExample: 'drag',
  meaningToggle: 'Search by meaning',
  meaningAbout:
    'Finds messages about what you describe even when the words differ. Turning it on downloads a model of about 130 MB once; your messages are then prepared in the background, paused while replies are written.',
  preparedLabel: 'Messages prepared',
  prepared: '{indexed} of {total} messages prepared.',
  ready: 'All {total} messages are ready.',
} as const;
