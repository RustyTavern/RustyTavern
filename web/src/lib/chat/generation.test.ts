// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, describe, expect, it, vi } from 'vitest';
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

describe('the order while a reply starts', () => {
  const a = job({ id: 1, status: 'queued', position: 1, starting: true });
  const b = job({ id: 2, chat_id: 2, status: 'queued', position: 2 });
  const c = job({ id: 3, chat_id: 3, status: 'queued', position: 3 });
  const moved = { ...c, position: 0, rev: 2 };
  const ids = (q: GenQueue) => q.items.map((g) => g.id);

  afterEach(() => void vi.restoreAllMocks());

  async function loaded(...items: Generation[]) {
    const q = new GenQueue();
    vi.spyOn(http, 'get').mockResolvedValueOnce(items.map((g) => ({ ...g }))); // the queue changes its jobs
    await q.load();
    return q;
  }

  it('a started job stays first when news about others and itself comes in', async () => {
    const q = await loaded(a, b, c);
    vi.spyOn(http, 'get').mockRejectedValue(new Error('offline'));
    q.apply({ op: 'moved', generation: moved });
    // News from the database does not know that the job has started.
    q.apply({ op: 'progress', generation: { ...a, starting: false } });
    expect(ids(q)).toEqual([1, 3, 2]);
  });

  it('a move asks the server which jobs have started', async () => {
    const q = await loaded({ ...a, starting: false }, b, c);
    vi.spyOn(http, 'get').mockResolvedValueOnce([a, moved, b]);
    q.apply({ op: 'moved', generation: moved });
    await vi.waitFor(() => expect(ids(q)).toEqual([1, 3, 2]));
  });

  it('an answer older than the news about a job does not count', async () => {
    const q = await loaded({ ...a, starting: false }, b, c);
    let answer!: (g: Generation[]) => void;
    vi.spyOn(http, 'get').mockReturnValueOnce(new Promise((done) => (answer = done)));
    q.apply({ op: 'moved', generation: moved });
    q.apply({ op: 'requeued', generation: { ...a, starting: false, rev: 5 } });
    answer([a, moved, b]);
    await new Promise((done) => setTimeout(done));
    expect(ids(q)).toEqual([3, 1, 2]);
  });

  it('a job that made room before it ran no longer comes first', async () => {
    const q = await loaded({ ...a, kind: 'summary', priority: -1 });
    // It was still `queued`, so no event says that it stepped aside.
    const back = { ...a, kind: 'summary' as const, priority: -1, starting: false };
    vi.spyOn(http, 'get').mockResolvedValue([{ ...b, starting: true }, back]);
    q.apply({ op: 'queued', generation: b });
    await vi.waitFor(() => expect(ids(q)).toEqual([2, 1]));
  });

  it('news about many jobs at once asks once, and once more after it', async () => {
    const q = await loaded(b);
    const answers: ((g: Generation[]) => void)[] = [];
    const get = vi.spyOn(http, 'get').mockClear().mockImplementation(() => new Promise((done) => answers.push(done)));
    for (let id = 10; id < 30; id++) q.apply({ op: 'queued', generation: job({ id, status: 'queued', position: id }) });
    expect(get).toHaveBeenCalledTimes(1);
    answers[0]!([]);
    await vi.waitFor(() => expect(get).toHaveBeenCalledTimes(2));
    answers[1]!([{ ...b, starting: true }]);
    await vi.waitFor(() => expect(q.items.find((g) => g.id === 2)?.starting).toBe(true));
    expect(get).toHaveBeenCalledTimes(2);
  });

  it('a reply that runs asks again, as a job may have made room for it', async () => {
    const q = await loaded({ ...a, kind: 'summary', priority: -1 }, { ...c, priority: -1 }, b);
    vi.spyOn(http, 'get').mockResolvedValue([{ ...a, kind: 'summary', priority: -1, starting: false }]);
    q.apply({ op: 'started', generation: { ...b, status: 'running', rev: 2 } });
    await vi.waitFor(() => expect(q.items.find((g) => g.id === 1)?.starting).toBe(false));
  });

  it('a job that waits for an answer is listed before one that starts, as on the server', async () => {
    expect(ids(await loaded(a, { ...b, status: 'waiting' }))).toEqual([2, 1]);
  });

  it('a job that goes back to the queue waits like the others', async () => {
    const q = await loaded(a, { ...b, priority: 1 });
    expect(ids(q)).toEqual([1, 2]);
    q.apply({ op: 'requeued', generation: { ...a, starting: false, rev: 2 } });
    expect(ids(q)).toEqual([2, 1]);
  });
});
