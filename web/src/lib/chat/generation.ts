// SPDX-License-Identifier: AGPL-3.0-or-later
// Asking for a reply. The generation API (server-owned generation with a
// queue) lands in a later milestone phase; until then this tries the
// proposed endpoint and says plainly when the server does not have it.
//
// Demo mode (`localStorage['rt.demo'] = '1'`) streams a canned local reply
// into the open chat, to exercise the streaming renderer, reasoning blocks
// and the typing indicator without a model. Demo replies are never saved.

import { ApiError, http, newOpId } from '../api/http';
import type { GenerateKind, GenerateRequest, Message, StreamEvent } from '../api/types';
import type { ChatState } from './chat.svelte';

export class GenerationUnavailable extends Error {
  constructor() {
    super('This server cannot generate replies yet. Connections and the generation queue arrive in a later update.');
  }
}

export function demoMode(): boolean {
  try {
    return localStorage.getItem('rt.demo') === '1';
  } catch {
    return false;
  }
}

export async function generate(chat: ChatState, kind: GenerateKind): Promise<void> {
  if (demoMode()) return demo(chat);
  const body: GenerateRequest = { op_id: newOpId(), kind, base_rev: chat.rev };
  try {
    await http.post(`/api/chats/${chat.id}/generate`, body);
  } catch (e) {
    if (e instanceof ApiError && (e.status === 404 || e.status === 405)) throw new GenerationUnavailable();
    throw e;
  }
}

const DEMO_REASONING =
  'The user greeted the character. Stay in voice, describe the room briefly, then answer with a question to keep the scene moving.';
const DEMO_TEXT = [
  '*She looks up from the ledger, quill still in hand, and studies you for a long moment.*',
  '"You took your time," she says, closing the book with a soft thump. "The storm has the roads in a terrible state, I imagine."',
  'The fire in the hearth pops. Somewhere upstairs a door creaks shut.',
  '- a cup of tea, still steaming\n- a map, weighted down with a dagger\n- a letter with a broken seal',
  '"So," *she leans back,* "are you going to tell me what you found, or do I have to guess?"',
].join('\n\n');

let demoId = -1;

/** Streams a local reply token by token, like the server will. */
async function demo(chat: ChatState): Promise<void> {
  const last = chat.messages[chat.messages.length - 1];
  const name = chat.members[0]?.name ?? 'Character';
  const m: Message = {
    id: demoId--,
    chat_id: chat.id,
    parent_id: last?.id ?? null,
    author_kind: 'character',
    author_id: null,
    author_name: name,
    hidden: false,
    status: 'streaming',
    active_swipe: 0,
    swipe_count: 1,
    parts: [],
    rev: 1,
    created_at: Math.floor(Date.now() / 1000),
    extra: { demo: true },
    siblings: 1,
    sibling_index: 0,
  };
  chat.messages.push(m);
  const ev = (e: StreamEvent) => chat.applyStream(e);
  ev({ type: 'typing', name, active: true });
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  for (const [part, text] of [
    ['reasoning', DEMO_REASONING],
    ['text', DEMO_TEXT],
  ] as const) {
    let offset = 0;
    for (const chunk of text.match(/.{1,6}/gs) ?? []) {
      ev({ type: 'delta', message_id: m.id, part, offset, text: chunk });
      offset += chunk.length;
      await sleep(25);
    }
  }
  ev({ type: 'status', message_id: m.id, status: 'complete' });
  ev({ type: 'typing', name, active: false });
}
