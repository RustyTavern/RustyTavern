// SPDX-License-Identifier: AGPL-3.0-or-later
// The frame around every page: navigation, tabs, login.

export const shell = {
  nav: {
    label: 'Pages',
    characters: 'Characters',
    search: 'Search',
    searchHint: 'Search messages in all chats',
    settings: 'Settings',
    trash: 'Trash',
    queue: 'Queue ({count})',
    queueHint: 'Replies being written or waiting',
    unsent: '{count} unsent',
    unsentHint: 'Changes waiting to be sent',
  },
} as const;
