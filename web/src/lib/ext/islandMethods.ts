// SPDX-License-Identifier: AGPL-3.0-or-later
// Everything a SillyTavern extension's island can ask for. As in methods.ts,
// each entry says which permission it needs and what its parameters look
// like, and the server checks the permission again. There is no call that
// changes another extension's data or anything else in the app.

import type { SendAs, StPrompt } from '../api/types';
import { findCommand } from '../chat/commands';
import { type Method, method } from './connection';
import type { IslandContext as C } from './island';
import { change, toast } from './methods';
import { type Command, registry } from './registry.svelte';
import { Refused, int, json, list, obj, oneOf, orNull, str } from './validate';

const MAX_JSON = 4_000_000;
const MAX_TEXT = 1_000_000;
const MAX_COMMANDS = 20;

const none = obj({});
const text = str(MAX_TEXT);
const word = str(32, /^[a-z][a-z0-9-]*$/);
const id = int(1);

function openChat(c: C): number {
  if (c.island.chatId === null) throw new Refused('no_chat', 'no chat is open');
  return c.island.chatId;
}

/** `{ depth }` or `{ after }`. */
const place = (v: unknown, at: string): StPrompt['place'] => {
  const p = obj({}, { depth: int(0, 10_000), after: id })(v, at);
  if (p.after !== undefined) return { after: p.after };
  if (p.depth !== undefined) return { depth: p.depth };
  throw new Refused('bad_params', `${at} needs depth or after`);
};

function addCommand(c: C, p: { name: string; aliases: string[]; help: string; named: string[]; argName?: string }): void {
  const taken = (name: string) => {
    const other = findCommand(name) as Partial<Command> | undefined;
    return other !== undefined && other.extension !== c.extension.id;
  };
  if (taken(p.name)) throw new Refused('name_taken', `there is already a command /${p.name}`);
  const takes = p.argName !== undefined || p.named.length > 0;
  const command: Command = {
    name: p.name,
    aliases: p.aliases.filter((a) => !taken(a)),
    // Which argument may be left out is up to its own code.
    arg: takes ? 'optional' : 'none',
    usage: `/${p.name}${p.argName === undefined ? '' : ` [${p.argName}]`}`,
    help: p.help,
    named: p.named,
    extension: c.extension.id,
    by: c.extension.name,
  };
  const others = registry.commands.filter((x) => x.extension !== c.extension.id || x.name !== p.name);
  if (others.filter((x) => x.extension === c.extension.id).length >= MAX_COMMANDS) throw new Refused('too_large', `an extension can add at most ${MAX_COMMANDS} commands`);
  registry.commands = [...others, command];
}

export const ISLAND_METHODS = new Map<string, Method<C>>([
  [
    'ext.started',
    method(null, none, (c: C) => {
      c.island.started = true;
      registry.setStatus(c.extension.id, { state: 'running' });
    }),
  ],
  ['ext.failed', method(null, obj({ message: str(10_000) }), (c: C, p) => c.fail(p.message.slice(0, 500)))],
  ['ext.done', method(null, obj({ run: id, error: orNull(str(10_000)) }, { value: json(MAX_TEXT) }), (c: C, p) => c.connection.finished(p.run, p.error && p.error.slice(0, 500), p.value))],
  ['st.toast', method(null, obj({ kind: oneOf('info', 'error'), text: str(300) }), (c: C, p) => toast(c, p.text, p.kind))],

  // ---- what it keeps ----
  ['st.settings', method('storage', obj({ value: json(MAX_JSON) }), (c: C, p) => c.island.saveSettings(p.value))],
  ['st.metadata', method('storage', obj({ chatId: id, value: json(MAX_JSON) }), (c: C, p) => c.island.saveMetadata(p.chatId, p.value))],
  ['st.messageData', method('message:data', obj({ id, value: json(MAX_JSON) }), (c: C, p) => c.island.saveMessage(p.id, p.value))],
  [
    'st.prompts',
    method('prompt', obj({ chatId: id, prompts: list(obj({ text, role: oneOf('system', 'user', 'assistant'), place }), 200) }), (c: C, p) => c.island.savePrompts(p.chatId, p.prompts)),
  ],

  // ---- the chat ----
  [
    'st.system',
    method('chat:write', obj({ text: str(MAX_TEXT, /\S/) }), async (c: C, p) => {
      const chat = openChat(c);
      const as: SendAs = 'system';
      await change(`${c.island.base}/chats/${chat}/messages`, { text: await c.island.fill(p.text, chat), send_as: as });
    }),
  ],

  // ---- the model ----
  [
    'st.quiet',
    method('generate:chat', obj({ token: id, prompt: str(MAX_TEXT, /\S/) }), async (c: C, p) => {
      const chat = openChat(c);
      const messages = [{ role: 'system', content: await c.island.fill(p.prompt, chat) }];
      return c.island.ask(p.token, chat, { chat_id: chat, context: 'chat', messages });
    }),
  ],
  [
    'st.request',
    method(
      'generate',
      obj({ token: id, connection: id, messages: list(obj({ role: oneOf('system', 'user', 'assistant'), content: text }), 5000) }, { maxTokens: int(1, 1_000_000) }),
      (c: C, p) => {
        const chat = c.island.chatId === null ? {} : { chat_id: c.island.chatId };
        return c.island.ask(p.token, null, { ...chat, context: 'none', connection_id: p.connection, messages: p.messages, max_tokens: p.maxTokens });
      },
    ),
  ],
  ['st.cancel', method('generate', obj({ token: id }), (c: C, p) => c.island.cancel(p.token))],
  [
    'st.prompt',
    method('prompt:read', obj({ chatId: id, from: id, to: id }, { connection: id, maxTokens: int(1) }), (c: C, p) =>
      c.island.promptOf(p.chatId, p.from, p.to, p.connection, p.maxTokens),
    ),
  ],

  // ---- commands and tools ----
  [
    'st.command',
    method('ui:slash-command', obj({ name: word, aliases: list(word, 10), help: str(200, /\S/), named: list(str(40), 20) }, { argName: str(40, /\S/) }), addCommand),
  ],
  [
    'st.tools',
    method('tools', obj({ tools: list(obj({ name: str(64, /\S/), label: str(80), description: str(10_000), parameters: json(100_000) }), 32) }), (c: C, p) => c.island.saveTools(p.tools)),
  ],
]);
