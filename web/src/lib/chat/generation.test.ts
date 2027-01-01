// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it, vi } from 'vitest';
import { http } from '../api/http';
import type { Generation } from '../api/types';
import { GenQueue, isReply } from './generation.svelte';

function job(over: Partial<Generation>): Generation {
  return { id: 1, chat_id: 1, kind: 'new', status: 'running', priority: 0, position: 1, rev: 1, ...over } as Generation;
}

describe('jobs that are not replies', () => {
  it('a text job about a chat is not its reply', () => {
    const q = new GenQueue();
    q.apply({ op: 'started', generation: job({ id: 1, kind: 'text' }) });
    q.apply({ op: 'queued', generation: job({ id: 2, kind: 'summary', status: 'queued' }) });
    expect(q.items).toHaveLength(2);
    expect(q.forChat(1)).toBeNull();
    q.apply({ op: 'queued', generation: job({ id: 3, status: 'queued' }) });
    expect(q.forChat(1)?.id).toBe(3);
  });

  it('a job without a chat or of an unknown kind is no reply', () => {
    expect(isReply(job({ kind: 'text', chat_id: null }))).toBe(false);
    expect(isReply(job({ kind: 'unknown' }))).toBe(false);
    expect(isReply(job({ kind: 'impersonate' }))).toBe(true);
  });
});

describe('the answer to a request for a reply', () => {
  it('does not replace newer news about the job', async () => {
    const q = new GenQueue();
    const queued = job({ id: 7, status: 'queued', progress: null });
    vi.spyOn(http, 'post').mockImplementationOnce(async () => {
      q.apply({ op: 'progress', generation: { ...queued, progress: { queue_position: 0, wait_seconds: 0, loading: 'big' } } });
      return queued;
    });
    await q.generate(1, 'new');
    expect(q.forChat(1)?.progress?.loading).toBe('big');
  });

  it('shows the job when no news came before it', async () => {
    const q = new GenQueue();
    vi.spyOn(http, 'post').mockResolvedValueOnce(job({ id: 8, status: 'queued' }));
    await q.generate(1, 'new');
    expect(q.forChat(1)?.id).toBe(8);
  });
});
