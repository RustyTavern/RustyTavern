// SPDX-License-Identifier: AGPL-3.0-or-later
// Replies are server jobs (core rule 4): asking for one queues it, the
// server streams the text into the message, and every device sees it through
// `generation` and `generation_text` events. This module keeps the active
// part of the queue and turns those events into what the chat shows.

import { http, newOpId } from '../api/http';
import { modelName } from '../connections/add';
import type { GenerateRequest, Generation, GenerationEvent, PromptHeard, ServiceProgress } from '../api/types';
import { t } from '../i18n/index.svelte';
import { registry } from '../ext/registry.svelte';
import { tabOverrides } from '../settings/tabOverrides.svelte';

/** The kinds that write a reply. Summary and text jobs run beside replies and
 *  keep their text on the job. */
export type ReplyKind = 'new' | 'swipe' | 'continue' | 'impersonate';
/** A job that writes a reply, so it always has a chat. */
export type ReplyJob = Generation & { kind: ReplyKind; chat_id: number };

/** A prompt edited in the inspector, with who heard what it was made from. */
export interface EditedPrompt {
  text: string;
  heard?: PromptHeard;
}

export function isReply(g: Generation): g is ReplyJob {
  return g.chat_id !== null && (g.kind === 'new' || g.kind === 'swipe' || g.kind === 'continue' || g.kind === 'impersonate');
}

function active(g: Generation): boolean {
  return g.status === 'queued' || g.status === 'running' || g.status === 'waiting';
}

/** A job that the server has started comes before those that wait, also while
 *  it is still `queued` because its prompt is built or its model loads. */
function stage(g: Generation): number {
  return g.status !== 'queued' ? 0 : g.starting ? 1 : 2;
}

function order(a: Generation, b: Generation): number {
  return stage(a) - stage(b) || b.priority - a.priority || a.position - b.position;
}

/** What a job waits for: a model that loads, or its place at a service that
 *  writes it later and the time left. The time is null when the service gave no estimate. */
export function progressText(p: ServiceProgress): { place: string; time: string | null } {
  if (p.loading) return { place: t('chat.progress.loading', { name: modelName(p.loading) }), time: null };
  const minutes = Math.ceil(p.wait_seconds / 60);
  return {
    place: p.queue_position > 0 ? t('chat.progress.ahead', { count: p.queue_position }) : t('chat.progress.writing'),
    time: minutes === 0 ? null : minutes === 1 ? t('chat.progress.soon') : t('chat.progress.left', { count: minutes }),
  };
}

export class GenQueue {
  /** Queued and running jobs, in run order. */
  items = $state<Generation[]>([]);
  /** Impersonations this device asked for: their text goes into this device's input box only. */
  private mine = new Set<number>();
  private finished = new Map<number, Generation>();
  private listeners = new Set<(g: Generation) => void>();

  async load(): Promise<void> {
    this.items = (await http.get<Generation[]>('/api/generations')).sort(order);
  }

  apply(e: GenerationEvent): void {
    const g = e.generation;
    const i = this.items.findIndex((x) => x.id === g.id);
    const cur = i >= 0 ? this.items[i] : undefined;
    if (cur && cur.rev > g.rev) return;
    if (active(g)) {
      // Events do not know that a job has started.
      const starting = g.status === 'queued' && e.op !== 'requeued' && (g.starting || !!cur?.starting);
      const now = { ...g, starting };
      if (cur) this.items[i] = now;
      else this.items.push(now);
      this.items.sort(order);
      const others = this.items.filter((x) => x.id !== g.id && x.status === 'queued');
      // One that runs may have had another make room for it.
      if (g.status === 'queued' ? others.length > 0 : others.some((x) => x.starting)) void this.findStarted();
      return;
    }
    if (i >= 0) this.items.splice(i, 1);
    this.finished.set(g.id, g);
    if (this.finished.size > 50) this.finished.delete(this.finished.keys().next().value!);
    if (this.mine.has(g.id)) this.settle(g);
  }

  private asking: Promise<void> | null = null;
  private askNext: Promise<void> | null = null;

  /**
   * Asks which jobs the server has started. No event tells: a job can start,
   * or make room for another, while it is `queued`. One request at a time, so
   * that an older answer never comes last: calls during one share the next.
   */
  private findStarted(): Promise<void> {
    if (this.asking) {
      this.askNext ??= this.asking.then(() => {
        this.askNext = null;
        return this.findStarted();
      });
      return this.askNext;
    }
    this.asking = this.readStarted().finally(() => (this.asking = null));
    return this.asking;
  }

  /** Without an answer the order stays as it is. */
  private async readStarted(): Promise<void> {
    const now = await http.get<Generation[]>('/api/generations').catch(() => []);
    for (const g of this.items) {
      const told = now.find((x) => x.id === g.id);
      // At another revision the answer or the item is older than the other.
      if (told?.rev === g.rev) g.starting = told.starting;
    }
    this.items.sort(order);
  }

  /** The chat's reply job. */
  forChat(chatId: number): ReplyJob | null {
    return this.items.filter(isReply).find((g) => g.chat_id === chatId) ?? null;
  }

  /** How many jobs run before this one. One that waits for the user's answer
   *  holds nothing up. */
  ahead(g: Generation): number {
    const at = this.items.findIndex((x) => x.id === g.id);
    return this.items.slice(0, Math.max(0, at)).filter((x) => x.status !== 'waiting').length;
  }

  /** Called with each finished job this device asked for. */
  onFinished(fn: (g: Generation) => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  /** `prompt` sends that exact text instead of building one (the inspector).
   *  `connectionId` uses that connection for this reply only.
   *  `instruction` says what this one reply should do (AST-01).
   *  `reviseRev` makes it a revision of the swipe shown at that message revision (AST-07). */
  async generate(chatId: number, kind: ReplyKind, target?: number, prompt?: EditedPrompt, connectionId?: number, instruction?: string, reviseRev?: number): Promise<Generation> {
    await registry.beforeReply?.({ chatId, kind, target });
    const body: GenerateRequest = { op_id: newOpId(), kind };
    if (target !== undefined) body.target = target;
    if (prompt !== undefined) {
      body.prompt = prompt.text;
      if (prompt.heard) body.heard = prompt.heard;
    }
    if (connectionId !== undefined) body.connection_id = connectionId;
    if (instruction) body.instruction = instruction;
    if (reviseRev !== undefined) {
      body.revise = true;
      body.base_rev = reviseRev;
    }
    const overrides = tabOverrides.forRequest(chatId);
    if (overrides) body.overrides = overrides;
    const g = await http.post<Generation>(`/api/chats/${chatId}/generate`, body);
    this.mine.add(g.id);
    // A fast backend can finish before this answer arrives.
    const done = this.finished.get(g.id);
    if (done) this.settle(done);
    // So can news that leaves the revision as it was, such as a model that loads: this answer is older.
    else if (!this.items.some((x) => x.id === g.id && x.rev >= g.rev)) this.apply({ op: 'queued', generation: g });
    return g;
  }

  async cancel(g: Generation): Promise<void> {
    await http.post(`/api/generations/${g.id}/cancel`, { op_id: newOpId() });
  }

  /** Moves a queued job to the front of its priority, or before another. */
  async move(g: Generation, before?: number): Promise<void> {
    await http.post(`/api/generations/${g.id}/move`, before === undefined ? { op_id: newOpId() } : { op_id: newOpId(), before });
  }

  private settle(g: Generation): void {
    this.mine.delete(g.id);
    for (const fn of this.listeners) fn(g);
  }
}

export const queue = new GenQueue();
