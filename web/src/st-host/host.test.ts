// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// The stand-ins for SillyTavern: that every listed name is there, and the
// rules for what an extension can save and add.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { beforeEach, describe, expect, test, vi } from 'vitest';
import { SlashCommand, SlashCommandNamedArgument, SlashCommandParser, parseArgs, runCommand } from './commands';
import { getContext } from './context';
import * as host from './host';
import { additions, intercept, readJson } from './model';
import { ANCHORS, CONTEXT, EVENTS, MODULES, standIn } from './modules';
import { build } from './page';
import { type AppMessage, type ChatState, type Init, connect } from './port';
import { extension_prompt_types, saveChat, setExtensionPrompt } from './save';
import * as s from './state';
import { fill } from './template';

const labels = { menu: 'Menu', settings: 'Settings', messages: 'Messages', ok: 'OK', yes: 'Yes', no: 'No', cancel: 'Cancel' };
const init: Init = {
  id: 'st-x', name: 'X', key: 'X', folder: 'X', script: 'index.js', style: '', interceptor: 'xInterceptor',
  readsChat: true, settings: { a: 1 }, connections: [{ id: 7, name: 'Local' }], chat: null, labels, theme: {},
};
const message = (id: number, text: string, data: unknown = null): AppMessage => ({ id, author: id % 2 ? 'character' : 'user', name: 'N', text, hidden: false, createdAt: 1, data });
const chat = (messages: AppMessage[]): ChatState => ({ id: 5, group: false, names: { user: 'Ann', char: 'Bo' }, messages, metadata: null, prompts: [], busy: false });

/** What the app was asked for. */
let calls: { m: string; p: any }[] = [];
beforeEach(() => {
  calls = [];
  const port = {
    onmessage: null as ((e: { data: unknown }) => void) | null,
    postMessage(d: { id: number; m: string; p: unknown }) {
      calls.push({ m: d.m, p: d.p });
      queueMicrotask(() => this.onmessage!({ data: { id: d.id, ok: true, r: null } }));
    },
  };
  connect(port as unknown as MessagePort, async () => null);
  s.start(structuredClone(init));
});

describe('what is listed is there', () => {
  test('each module passes on names that the host has', () => {
    const has = new Set(Object.keys(host));
    for (const [path, names] of Object.entries(MODULES)) {
      const missing = names.map((n) => n.split(' as ')[0]!).filter((n) => !has.has(n));
      expect(missing, path).toEqual([]);
    }
    expect(standIn('script.js', ['a'])).toBe("export { a } from './host.js';\n");
    expect(standIn('scripts/x/y.js', ['a', 'b as default'])).toBe("export { a, b as default } from '../../host.js';\n");
  });

  test('the context has the listed fields and no others', () => {
    expect(Object.keys(getContext()).sort()).toEqual([...CONTEXT].sort());
  });

  test('the page has the listed anchors', () => {
    build(labels, true);
    for (const a of ANCHORS) expect(document.querySelector(a) ?? document.querySelector('template')?.content.querySelector(a), a).not.toBeNull();
  });

  test('docs/st-extensions.md lists all of it', () => {
    const text = readFileSync(join(import.meta.dirname, '../../../docs/st-extensions.md'), 'utf8');
    const names = Object.entries(MODULES).flatMap(([path, list]) => [path, ...list.map((n) => n.split(' as ').at(-1)!)]);
    const missing = [...names, ...ANCHORS, ...CONTEXT, ...Object.keys(EVENTS)].filter((n) => !text.includes(`\`${n}\``));
    expect(missing).toEqual([]);
  });
});

describe('saveChat', () => {
  test('sends its own key of the messages that changed', async () => {
    s.setChat(chat([message(1, 'one', { v: 1 }), message(2, 'two')]));
    s.chat[1]!.extra.X = { v: 2 };
    await saveChat();
    expect(calls).toEqual([{ m: 'st.messageData', p: { id: 2, value: { v: 2 } } }]);
    await saveChat();
    expect(calls).toHaveLength(1);
    delete s.chat[0]!.extra.X;
    await saveChat();
    expect(calls[1]).toEqual({ m: 'st.messageData', p: { id: 1, value: null } });
  });

  test.each<[string, () => void]>([
    ['text', () => (s.chat[0]!.mes = 'new')],
    ['name', () => (s.chat[0]!.name = 'new')],
    ['hiding', () => (s.chat[0]!.is_system = true)],
    ["another extension's key", () => (s.chat[0]!.extra.Y = 1)],
    ['a removed message', () => s.chat.pop()],
    ['an added message', () => s.chat.push({ ...s.chat[0]!, rt_id: 9 })],
    ['another order', () => s.chat.reverse()],
  ])('refuses and undoes a change of %s', async (_, edit) => {
    const all = [message(1, 'one'), message(2, 'two')];
    s.setChat(chat(all));
    edit();
    await expect(saveChat()).rejects.toThrow('only extra.X');
    expect(calls).toEqual([]);
    expect(s.chat).toEqual(all.map(s.fresh));
  });

  test('keeps its own change beside a refused one, also when that removes its key', async () => {
    s.setChat(chat([message(1, 'one', 'old')]));
    s.chat[0]!.mes = 'new';
    delete s.chat[0]!.extra.X;
    await expect(saveChat()).rejects.toThrow('only extra.X');
    expect(calls).toEqual([{ m: 'st.messageData', p: { id: 1, value: null } }]);
    expect(s.chat[0]).toEqual(s.fresh(message(1, 'one')));
  });
});

describe('text in the prompt', () => {
  test('is sent once for many changes, and only what stands in the chat', async () => {
    s.setChat(chat([]));
    vi.spyOn(console, 'error').mockImplementationOnce(() => undefined);
    setExtensionPrompt('a', 'A', extension_prompt_types.IN_CHAT, 2, false, 1);
    setExtensionPrompt('b', 'B', extension_prompt_types.IN_PROMPT, 0);
    setExtensionPrompt('c', '', extension_prompt_types.IN_CHAT, 0);
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]!.p).toEqual({ chatId: 5, prompts: [{ text: 'A', role: 'user', place: { depth: 2 } }] });
  });

  test('from the function before a reply goes after the message in front of it', async () => {
    s.setChat(chat([message(1, 'one'), message(2, 'two')]));
    (globalThis as any).xInterceptor = (c: any[]) => {
      c.splice(1, 0, { mes: 'added', is_system: true });
      c[0].mes = 'no effect';
      c.pop();
    };
    await intercept(null, 'normal');
    expect(calls[0]!.p.prompts).toEqual([{ text: 'added', role: 'system', place: { after: 1 } }]);
    expect(s.chat[0]!.mes).toBe('one');
    // What it adds before the first message has no place.
    expect(additions([{ mes: 'x' }, { rt_id: 1 }, { mes: '' }])).toEqual([]);
  });
});

test('events tell late listeners of the open chat, and one that fails stops no other', async () => {
  vi.spyOn(console, 'error').mockImplementationOnce(() => undefined);
  const heard: unknown[] = [];
  s.eventSource.on(EVENTS.MESSAGE_SENT, () => {
    throw new Error('x');
  });
  s.eventSource.once(EVENTS.MESSAGE_SENT, (i) => heard.push(i));
  await s.eventSource.emit(EVENTS.MESSAGE_SENT, 3);
  await s.eventSource.emit(EVENTS.MESSAGE_SENT, 4);
  expect(heard).toEqual([3]);
  await s.eventSource.emit(EVENTS.CHAT_CHANGED, '5');
  const late = vi.fn();
  s.eventSource.on(EVENTS.CHAT_CHANGED, late);
  await vi.waitFor(() => expect(late).toHaveBeenCalledWith('5'));
});

test('commands get their named arguments and the rest', async () => {
  const callback = vi.fn();
  const c = SlashCommand.fromProps({ name: 'roll', aliases: ['r'], callback, namedArgumentList: [SlashCommandNamedArgument.fromProps({ name: 'quiet' }), SlashCommandNamedArgument.fromProps({ name: 'as' })] });
  expect(parseArgs(c, ' quiet=true as="Ann Lee"  2d6 x=1')).toEqual([{ quiet: 'true', as: 'Ann Lee' }, '2d6 x=1']);
  expect(parseArgs(c, 'other=1 2d6')).toEqual([{}, 'other=1 2d6']);
  SlashCommandParser.addCommandObject(c);
  expect(calls[0]).toEqual({ m: 'st.command', p: { name: 'roll', aliases: ['r'], help: 'roll', named: ['quiet', 'as'] } });
  await runCommand('r', '2d6');
  expect(callback).toHaveBeenCalledWith({}, '2d6');
});

test('the JSON is found in what a model writes around it', () => {
  expect(readJson('Here:\n```json\n{"a":[1]}\n```\nDone.')).toEqual({ a: [1] });
  expect(readJson('[1, 2]')).toEqual([1, 2]);
  expect(() => readJson('no')).toThrow('valid JSON');
});

test('templates: values are escaped unless asked, with if, each and else', () => {
  expect(fill('{{a.b}} {{{a.b}}} {{x}}', { a: { b: '<b>' } })).toBe('&lt;b&gt; <b> ');
  expect(fill('{{#each l}}{{@index}}{{this.n}}{{#if this.y}}!{{else}}?{{/if}} {{else}}none{{/each}}.', { l: [{ n: 'a', y: 1 }, { n: 'b' }] })).toBe('0a! 1b? .');
  expect(fill('{{#each l}}x{{else}}none{{/each}}', { l: [] })).toBe('none');
  expect(fill('{{constructor}}{{l.length}}', { l: 'ab' })).not.toContain('function');
  expect(() => fill('{{#with a}}{{/with}}', {})).toThrow('#with');
});
