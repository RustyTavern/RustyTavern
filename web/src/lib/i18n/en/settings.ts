// SPDX-License-Identifier: AGPL-3.0-or-later
// Settings pages.

export const settings = {
  jsonl: {
    title: 'Chat files for SillyTavern',
    toggle: 'Also save my chats as SillyTavern .jsonl files',
    about:
      "For tools that read SillyTavern chat files. Your chats stay in RustyTavern's database; the files are a copy, updated a few seconds after each change and paused while a reply is written.",
    writingTo: 'Writing to {folder}.',
    progress: { one: '{written} of {count} chat up to date.', other: '{written} of {count} chats up to date.' },
    progressLast: {
      one: '{written} of {count} chat up to date, last file written {when}.',
      other: '{written} of {count} chats up to date, last file written {when}.',
    },
    changeFolder: 'Change folder…',
    dialogTitle: 'Write chat files',
    folder: 'Folder',
    folderPlaceholder: 'Full path of a folder',
    folderHelp:
      "Leave empty for the data folder's own chats folder. You can point this at a SillyTavern user's chats folder: files RustyTavern did not write are never overwritten, and a chat whose name is taken gets another file name.",
    willWrite: {
      one: '{count} chat will be written to {folder}, then kept up to date.',
      other: '{count} chats will be written to {folder}, then kept up to date.',
    },
    noFolder: 'Your account name is not a plain folder name, so the files need a folder. Ask an admin to set this up.',
    start: 'Start writing',
  },
} as const;
