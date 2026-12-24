// SPDX-License-Identifier: AGPL-3.0-or-later
// What runs in an island (EXT-07, docs/extension-sandbox.md): our stand-in
// for the part of SillyTavern that a supported extension uses. It has no
// code of SillyTavern's. The page is sandboxed and holds nothing secret;
// everything reaches the app through the port.

import * as Popper from '@popperjs/core';
import DOMPurify from 'dompurify';
import droll from 'droll';
import $ from 'jquery';
import { runCommand, runTool } from './commands';
import { getContext } from './context';
import { intercept } from './model';
import { build, drawChat, drawMessage } from './page';
import { toastr } from './popup';
import { type AppMessage, type ChatState, type Init, call, connect, fault, on } from './port';
import { leave } from './save';
import * as s from './state';

export * from './commands';
export * from './context';
export * from './model';
export * from './page';
export * from './popup';
export * from './rest';
export * from './save';
export * from './state';

function setTheme(theme: Record<string, string>): void {
  for (const [k, v] of Object.entries(theme)) document.documentElement.style.setProperty(k, v);
}

const run = (target: string, d: Record<string, unknown>): unknown => {
  if (target.startsWith('command:')) return runCommand(target.slice('command:'.length), String(d.arg ?? ''));
  if (target === 'tool') return runTool(String(d.tool), d.arguments);
  if (target === 'before-reply') return intercept(d.before as number | null, String(d.type));
  throw fault(`cannot run ${target}`);
};

function changeChat(c: ChatState | null): Promise<void> {
  leave(c ? String(c.id) : undefined);
  s.setChat(c);
  drawChat();
  return s.eventSource.emit(s.event_types.CHAT_CHANGED, s.chatId);
}

async function begin(i: Init): Promise<void> {
  s.start(i);
  setTheme(i.theme);
  build(i.labels, i.readsChat);
  on<Record<string, string>>('theme', setTheme);
  on<{ id: number; name: string }[]>('connections', s.setConnections);
  on<boolean>('busy', s.setBusy);
  on<ChatState | null>('chat', changeChat);
  on<AppMessage>('message', (m) => drawMessage(s.setMessage(m)));
  on<{ event: keyof typeof s.event_types; id: number | null; type?: string }>('happened', async ({ event, id, type }) => {
    if (type) s.setLastType(type);
    const at = id === null ? s.chat.length : s.chat.findIndex((m) => m.rt_id === id);
    await s.eventSource.emit(s.event_types[event], at, type);
  });

  Object.assign($.fn, {
    // Of a plugin SillyTavern loads: here it changes at once.
    transition(this: JQuery, css: Record<string, string | number>) {
      const { duration: _, easing: __, ...rest } = css;
      return this.css(rest);
    },
  });
  Object.assign(window, { $, jQuery: $, toastr, SillyTavern: { getContext, libs: { DOMPurify, Popper, droll } } });

  if (i.style) {
    const link = document.createElement('link');
    link.rel = 'stylesheet';
    link.href = `scripts/extensions/third-party/${i.folder}/${i.style}`;
    document.head.append(link);
  }
  s.setChat(i.chat);
  try {
    await import(/* @vite-ignore */ new URL(`scripts/extensions/third-party/${i.folder}/${i.script}`, document.baseURI).href);
  } catch (e) {
    return void (await call('ext.failed', { message: e instanceof Error ? e.message : String(e) }));
  }
  await call('ext.started');
  // It may have added buttons to the template, now or by the time it listens.
  s.eventSource.late = drawChat;
  drawChat();
  await s.eventSource.emit(s.event_types.APP_READY);
  await s.eventSource.emit(s.event_types.CHAT_CHANGED, s.chatId);
}

addEventListener(
  'message',
  (e) => {
    const [port] = e.ports;
    if (e.source !== parent || !port) return;
    connect(port, async (target, d) => run(target, d));
    void begin(e.data as Init);
  },
  { once: true },
);
