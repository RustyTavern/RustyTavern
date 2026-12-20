// SPDX-License-Identifier: AGPL-3.0-or-later
// User-facing text for the parts of the UI that share wording. One place, so
// the same thing has the same name everywhere and translation can follow.
//
// Two words for two different things, never mixed:
//   branch: another line of replies inside the same chat.
//   copy:   a separate chat that starts with the same messages.

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export const S = {
  message: {
    actions: 'Message actions',
    edit: 'Edit',
    copyText: 'Copy text',
    loreShow: 'Show lore used',
    loreHide: 'Hide lore used',
    branch: 'Branch from here',
    copyChat: 'Copy chat up to here',
    del: 'Delete message',
    delFrom: 'Delete this and later messages',
    delConfirm: 'Delete this message?',
    delFromConfirm: 'Delete this message and everything after it on this branch?',
    deleted: (n: number) => `Deleted ${plural(n, 'message', 'messages')}.`,
    undo: 'Undo',
    branched: 'Branching here: what you send next starts a new branch. The old messages stay on their branch.',
  },
  branches: {
    title: 'Branches',
    menu: 'Branches…',
    one: () => `This chat has one branch. Use "${S.message.branch}" on an earlier message, or edit an earlier message, to start another.`,
    pick: 'Pick a branch to continue it. The one you are on is marked.',
    folded: (n: number) => `+${plural(n, 'message', 'messages')}`,
  },
  chat: {
    copy: 'Copy chat',
  },
  nav: {
    label: 'Pages',
    characters: 'Characters',
    search: 'Search',
    searchHint: 'Search messages in all chats',
    settings: 'Settings',
    trash: 'Trash',
    queue: (n: number) => `Queue (${n})`,
    queueHint: 'Replies being written or waiting',
    unsent: (n: number) => `${n} unsent`,
    unsentHint: 'Changes waiting to be sent',
  },
  help: {
    or: 'or',
  },
  close: 'Close',
};
