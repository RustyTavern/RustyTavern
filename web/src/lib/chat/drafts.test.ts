// SPDX-License-Identifier: AGPL-3.0-or-later
import 'fake-indexeddb/auto';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { resetForTests } from '../idb';
import { clearDraft, flushAll, loadDraft, saveDraft } from './drafts';

describe('drafts', () => {
  beforeEach(() => resetForTests());

  it('survives a reload once flushed', async () => {
    saveDraft('chat:1', 'half typed');
    flushAll();
    await vi.waitFor(async () => expect(await loadDraft('chat:1')).toBe('half typed'));
  });

  it('writes the latest text once after a burst', async () => {
    vi.useFakeTimers();
    saveDraft('chat:2', 'a');
    saveDraft('chat:2', 'ab');
    saveDraft('chat:2', 'abc');
    await vi.advanceTimersByTimeAsync(400);
    vi.useRealTimers();
    await vi.waitFor(async () => expect(await loadDraft('chat:2')).toBe('abc'));
  });

  it('clearing removes it', async () => {
    saveDraft('chat:3', 'x');
    flushAll();
    clearDraft('chat:3');
    await vi.waitFor(async () => expect(await loadDraft('chat:3')).toBe(''));
  });
});
