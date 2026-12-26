// SPDX-License-Identifier: AGPL-3.0-or-later
// Rules of the memory books panel (MEM-01) that need no DOM or server: what
// a memory covers in a chat, what it costs, and where a moved one goes.

import type { Memory, MessageRef, TreeNode } from '../api/types';
import { utf8Length } from '../chat/utf8';

/** The same estimate as `rt_prompt::estimate_tokens`. */
export function estimateTokens(text: string): number {
  return Math.ceil((utf8Length(text) * 2) / 7);
}

/** The title, else how the text starts. */
export function nameOf(m: Pick<Memory, 'title' | 'content'>): string {
  if (m.title) return m.title;
  const line = [...(m.content.trim().split('\n')[0] ?? '')];
  return line.length > 40 ? `${line.slice(0, 40).join('')}…` : line.join('');
}

/** The messages of a chat, and the end of the branch on screen. */
export class Messages {
  private readonly byId: Map<number, TreeNode>;
  private readonly shown: Set<number>;
  /** The branch on screen with its deleted messages. */
  private readonly branch: Set<number>;

  constructor(
    tree: readonly TreeNode[],
    head: number | null,
  ) {
    this.byId = new Map(tree.map((n) => [n.id, n]));
    this.shown = new Set(head === null ? [] : this.path(head));
    this.branch = new Set(head === null ? [] : this.up(head).map((n) => n.id));
  }

  /** From a message to the first one of its branch. */
  private up(id: number): TreeNode[] {
    const out: TreeNode[] = [];
    for (let at = this.byId.get(id); at; at = at.parent_id === null ? undefined : this.byId.get(at.parent_id)) out.push(at);
    return out;
  }

  /** The messages up to `id` that are not deleted, oldest first. */
  path(id: number): number[] {
    const live = this.up(id).filter((n) => !n.deleted);
    return live.map((n) => n.id).reverse();
  }

  /** Whether it is on the branch on screen, also when it was deleted from the middle. */
  passed(id: number): boolean {
    return this.branch.has(id);
  }

  onScreen(id: number): boolean {
    return this.shown.has(id);
  }
}

export type Covered =
  /** Messages `from` to `to` of their branch, with `gaps` when it does not cover all of those; `first` is the one to go to. */
  | { kind: 'here'; from: number; to: number; gaps: boolean; first: number; onBranch: boolean }
  | { kind: 'gone' }
  | { kind: 'other'; chat: number; first: number };

/**
 * What a memory covers, seen from chat `chat`. Null when it covers nothing,
 * or when the chat's messages are not known yet.
 */
export function covered(m: Pick<Memory, 'chat_id' | 'ranges'>, chat: number | null, messages: Messages | null): Covered | null {
  const start = m.ranges[0];
  const end = m.ranges[m.ranges.length - 1];
  if (m.chat_id === null || !start || !end) return null;
  if (m.chat_id !== chat) return { kind: 'other', chat: m.chat_id, first: start.first };
  if (!messages) return null;
  const path = messages.path(end.last);
  const inside = path.map((id) => m.ranges.some((r) => id >= r.first && id <= r.last));
  const from = inside.indexOf(true);
  if (from < 0) return { kind: 'gone' };
  const to = inside.lastIndexOf(true) + 1;
  return { kind: 'here', from: from + 1, to, gaps: inside.slice(from, to).includes(false), first: path[from]!, onBranch: messages.onScreen(end.last) };
}

/** A fact or relationship of one character (MEM-08), which is no part of the story in a book. */
export function isItem(m: Pick<Memory, 'kind'>): boolean {
  return m.kind === 'fact' || m.kind === 'relationship';
}

/** The message an item was learned from or ended at, in the shape `covered` takes. */
export function origin(from: MessageRef | null): Pick<Memory, 'chat_id' | 'ranges'> {
  return from ? { chat_id: from.chat_id, ranges: [{ first: from.message_id, last: from.message_id }] } : { chat_id: null, ranges: [] };
}

/** Where an item ended as far as this chat is concerned: on the branch on screen, or in another chat. The server's rule is `item::holds`. */
export function endedHere(m: Pick<Memory, 'ended'>, chat: number | null, messages: Messages | null): MessageRef[] {
  return m.ended.filter((e) => e.chat_id !== chat || messages?.passed(e.message_id));
}

/** An item in one line. */
export function lineOf(m: Pick<Memory, 'title' | 'content'>): string {
  return m.title ? `${m.title}: ${m.content}` : m.content;
}

/** What the memories that are always in the prompt here cost. */
export function alwaysTokens(memories: readonly Memory[], chat: number | null, messages: Messages | null): number {
  const applies = (m: Memory) => {
    if (isItem(m)) {
      const from = m.learned_from;
      const learned = from?.chat_id !== chat || !messages || messages.passed(from.message_id);
      return learned && !endedHere(m, chat, messages).length;
    }
    const c = covered(m, chat, messages);
    return c === null || c.kind === 'other' || (c.kind === 'here' && c.onBranch);
  };
  // Where a combined memory does not apply, the server uses those it turned off instead.
  const used = (m: Memory): Memory[] =>
    applies(m) ? [m] : partsOf({ made_from: m.made_from.filter((f) => f.turned_off) }, memories).filter((x) => !x.enabled).flatMap(used);
  return memories
    .filter((m) => m.enabled)
    .flatMap(used)
    .filter((m) => m.mode === 'always')
    .reduce((sum, m) => sum + estimateTokens(isItem(m) ? lineOf(m) : m.content), 0);
}

/** The memories of the book that `m` was made from, in order. */
export function partsOf(m: Pick<Memory, 'made_from'>, book: readonly Memory[]): Memory[] {
  return book.filter((x) => m.made_from.some((f) => f.id === x.id));
}

/** The memories that are not part of another one in the book. Only these are listed; the others are shown inside theirs. A topic only read the memories it was written from. */
export function topLevel(book: readonly Memory[]): Memory[] {
  const parts = new Set(book.filter((m) => m.kind !== 'topic').flatMap((m) => m.made_from.map((f) => f.id)));
  return book.filter((m) => !parts.has(m.id));
}

const START = 100;
const STEP = 10;
/** `entries::MAX_ORDER` on the server. */
const MAX = 1_000_000;

export interface Reordered {
  id: number;
  order: number;
}

/**
 * The orders to save so that the memory at `from` ends up at `to`. Only its
 * own when there is room between its new neighbors, else as many as differ
 * once the whole book is numbered again.
 */
export function moved(list: readonly Pick<Memory, 'id' | 'order'>[], from: number, to: number): Reordered[] {
  const m = list[from];
  if (!m || from === to || to < 0 || to >= list.length) return [];
  const rest = list.filter((_, i) => i !== from);
  const before = rest[to - 1]?.order;
  const after = rest[to]?.order;
  let order: number;
  if (before === undefined) order = after! - STEP;
  else if (after === undefined) order = before + STEP;
  else order = Math.floor((before + after) / 2);
  const fits = (before === undefined || order > before) && (after === undefined || order < after) && Math.abs(order) <= MAX;
  if (fits) return [{ id: m.id, order }];
  const next = [...rest.slice(0, to), m, ...rest.slice(to)];
  return next.map((x, i) => ({ id: x.id, order: START + i * STEP, was: x.order })).filter((x) => x.order !== x.was).map(({ id, order }) => ({ id, order }));
}

/** The deepest a memory can be placed; the server holds the same limit. */
export const MAX_DEPTH = 1000;

/** A typed depth, or null when it is not one. */
export function parseDepth(raw: string): number | null {
  const n = Number(raw);
  return raw.trim() !== '' && Number.isInteger(n) && n >= 0 && n <= MAX_DEPTH ? n : null;
}
