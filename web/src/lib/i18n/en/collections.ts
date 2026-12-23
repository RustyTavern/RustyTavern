// SPDX-License-Identifier: AGPL-3.0-or-later
// Character collections, private notes, the gallery view and creator pages.

export const collections = {
  title: 'Collections',
  about: 'A character can be in any number of collections.',
  new: 'New collection',
  newOption: 'New collection…',
  namePrompt: 'Name of the new collection',
  renamePrompt: 'New name for the collection',
  trashConfirm: 'Move the collection "{name}" to the trash? Its characters stay in your library.',
  count: { one: '{count} character', other: '{count} characters' },
  show: 'Characters to show',
  all: 'All characters',
  empty: 'No characters in "{name}" yet. Select characters to add them.',
  conflict: 'The collections of a character you picked were changed somewhere else, so nothing was changed. They are up to date now; try again.',
  select: 'Select characters',
  pick: 'Select {name}',
  toolbar: 'Selected characters',
  selected: { one: '{count} selected', other: '{count} selected' },
  allShown: 'All shown',
  addTo: 'Add to collection',
  removeFrom: 'Remove from "{name}"',
  added: { one: 'Added {count} character to "{name}".', other: 'Added {count} characters to "{name}".' },
  removed: { one: 'Removed {count} character from "{name}".', other: 'Removed {count} characters from "{name}".' },
  view: {
    grid: 'Show the grid',
    gallery: 'Show the gallery',
  },
  creator: {
    title: 'Cards by {creator}',
    open: 'More by {creator}',
    none: 'No cards by {creator} in your library.',
  },
  note: {
    label: 'Private notes',
    hint: 'Only for you. Never part of the card or an export.',
    changed: 'changed',
    conflict: 'This note was also changed on another device. Your text is kept below; Save keeps yours, or take the other version:',
    empty: '(empty)',
  },
} as const;
