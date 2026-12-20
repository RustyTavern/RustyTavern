// SPDX-License-Identifier: AGPL-3.0-or-later
// Lorebook attachments: the books a character or a chat uses, where each
// comes from, attaching and detaching, priorities and turning a book off in
// one chat.

export const lorebooks = {
  title: "Lorebooks",
  menu: "Lorebooks…",
  attached: "Attached lorebooks",
  intro: {
    character: "Books this character uses in every chat, with the global books from World Info.",
    chat: "Books this chat uses, highest priority first. Books from the character or World Info can be turned off here for this chat only.",
  },
  loading: "Loading lorebooks…",
  empty: "No lorebooks apply. Attach one below or turn one on in World Info.",
  source: {
    global: "Global",
    character: "Character",
    group: "Group",
    chat: "This chat",
  },
  sourceHint: {
    global: "Turned on in World Info for every chat",
    character: "Attached to a character in this chat",
    group: "Attached to this group",
    chat: "Attached to this chat",
  },
  priority: "Priority for {name}",
  priorityHint: "Empty uses the book's own priority ({priority}). Higher goes first.",
  priorityInvalid: "Priority must be a whole number.",
  detach: "Detach",
  detachName: "Detach {name}",
  use: "Use in this chat",
  useName: "Use {name} in this chat",
  off: "Off in this chat",
  attach: "Attach",
  attachBook: "Book to attach",
  attachTo: "Attach to",
  pick: "Choose a book",
  target: {
    chat: "This chat",
    group: "This group",
  },
  conflict: "These lorebooks were changed somewhere else. The list has been reloaded; make your change again.",
} as const;
