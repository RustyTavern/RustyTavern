// SPDX-License-Identifier: AGPL-3.0-or-later
// Slash command help and errors (lib/chat/commands.ts). Command names stay
// fixed in every locale; only what is said about them is here. Lines that
// name a swipe live in terms.swipe.

export const commands = {
  continue: { help: 'Continue the last reply.' },
  reply: { help: 'Ask for a new reply without sending a message.' },
  guide: { usage: '/guide text', help: 'Ask for a new reply that follows this instruction. It is used once and is not added to the chat.' },
  revise: { usage: '/revise text' },
  impersonate: { usage: '/impersonate [instruction]', help: 'Write my reply for me, into the message box, following the instruction if there is one.' },
  stop: { help: 'Stop the reply being written. With none, stop the grammar fixes in this chat.' },
  persona: {
    usage: '/persona [name]',
    help: 'Speak as this persona in this chat. With no name, go back to your default.',
  },
  narrator: { usage: '/narrator text', help: 'Send the text as the narrator.' },
  system: { usage: '/system text', help: 'Send the text as a system note.' },
  send: { usage: '/send text', help: 'Send the text as you, even if it starts with a slash.' },
  hide: {
    usage: '/hide [number | from-to | all]',
    help: 'Hide messages from the model. They stay in the chat. Numbers count from the first message; with none, the last message.',
  },
  unhide: {
    usage: '/unhide [number | from-to | all]',
    help: 'Send hidden messages to the model again. With no number, the last message.',
  },
  fixGrammar: {
    usage: '/fix-grammar number | from-to | all [user]',
    help: 'Fix the grammar of these replies without writing them again. Add "user" to fix your own messages too. The number is at the top of each message.',
  },
  help: { help: 'Show this list.' },
  error: {
    notCommand: 'A command starts with a slash, for example /help.',
    noName: 'Type a command name after the slash, for example /help.',
    unknown:
      'There is no command /{word}. Nothing was sent. Type /help to see the commands, or /send to send text that starts with a slash.',
    unsupported: '/{word} was not run because {why}. Nothing was sent. Type /help to see what the commands take.',
    why: {
      macro: 'it uses a {macro}',
      block: 'it uses a script block',
      named: 'it uses a named argument ({name}=...)',
    },
    noArg: '/{name} takes nothing after it. Usage: {usage}',
    needsArg: '/{name} needs text after it. Usage: {usage}',
    badArg: '/{name} does not understand "{arg}". Usage: {usage}',
    noMessage: 'There is no message {number} in this chat.',
    pastEnd: 'There is no message {number} in this chat. The last one is {last}.',
    tooMany: '/{name} takes at most {max} messages at a time, and this is {count}. Use smaller ranges.',
    notLoaded: 'The earlier messages of this chat could not be loaded, so nothing was changed. Try again.',
    noMessages: 'There are no messages from {from} to {to} in this chat.',
    notRunnable: '/{name} is not a command.',
  },
  quickReply: {
    empty: 'It has no text.',
    unknown: 'There is no command /{word}.',
  },
  personaMatch: {
    ambiguous: 'More than one persona starts with "{name}": {names}. Type more of the name.',
    unknown: 'There is no persona named "{name}". Yours are: {names}.',
    none: 'There is no persona named "{name}". Add one under Settings, Personas.',
  },
} as const;
