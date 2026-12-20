// SPDX-License-Identifier: AGPL-3.0-or-later
// The same cases as crates/rt-client/src/ops.rs, so both clients follow one rule set.
import { describe, expect, it } from 'vitest';
import { OpQueue, backoff, classify, type Attempt } from './opqueue';

const err = (status: number, code: string, outcome: 'not_applied' | 'may_have_run'): Attempt => ({
  kind: 'error',
  status,
  code,
  outcome,
});

describe('op queue', () => {
  it('backoff doubles and caps', () => {
    expect([1, 2, 3, 6, 100].map(backoff)).toEqual([1000, 2000, 4000, 30000, 30000]);
  });

  it('classifies by outcome', () => {
    expect(classify({ kind: 'ok' }, 1, 0)).toEqual({ kind: 'done' });
    expect(classify({ kind: 'no_answer' }, 1, 10)).toEqual({ kind: 'retry_at', at: 1010 });
    expect(classify(err(503, 'unavailable', 'may_have_run'), 2, 0)).toEqual({ kind: 'retry_at', at: 2000 });
    expect(classify(err(409, 'conflict', 'not_applied'), 1, 0)).toEqual({ kind: 'conflict' });
    expect(classify(err(400, 'invalid', 'not_applied'), 1, 0)).toEqual({ kind: 'refused' });
    expect(classify(err(401, 'auth_required', 'not_applied'), 1, 0)).toEqual({ kind: 'auth_required' });
  });

  it('sends lanes in order, one at a time', () => {
    const q = new OpQueue<string>();
    q.push('a1', 'chat:1', 'first');
    q.push('a2', 'chat:1', 'second');
    q.push('b1', 'chat:2', 'other');
    expect(q.ready(0).map((p) => p.op_id)).toEqual(['a1', 'b1']);
    q.start('a1');
    expect(q.ready(0).map((p) => p.op_id)).toEqual(['b1']);
    q.finish('a1', { kind: 'ok' }, 0);
    expect(q.ready(0).map((p) => p.op_id)).toEqual(['a2', 'b1']);
  });

  it('retries with the same op_id and blocks the lane', () => {
    const q = new OpQueue<null>();
    q.push('a1', 'chat:1', null);
    q.push('a2', 'chat:1', null);
    q.start('a1');
    expect(q.finish('a1', { kind: 'no_answer' }, 100)).toEqual({ kind: 'retry_at', at: 1100 });
    expect(q.ready(500)).toEqual([]);
    expect(q.ready(1100).map((p) => p.op_id)).toEqual(['a1']);
    expect(q.nextWake()).toBe(1100);
  });

  it('drops conflicts and refusals', () => {
    const q = new OpQueue<null>();
    q.push('a1', 'chat:1', null);
    q.push('a2', 'chat:1', null);
    q.start('a1');
    expect(q.finish('a1', err(409, 'conflict', 'not_applied'), 0)?.kind).toBe('conflict');
    q.start('a2');
    expect(q.finish('a2', err(400, 'invalid', 'not_applied'), 0)?.kind).toBe('refused');
    expect(q.length).toBe(0);
  });

  it('waits for login, then resumes', () => {
    const q = new OpQueue<null>();
    q.push('a1', 'settings', null);
    q.start('a1');
    expect(q.finish('a1', err(401, 'auth_required', 'not_applied'), 0)?.kind).toBe('auth_required');
    expect(q.ready(2 ** 40)).toEqual([]);
    q.wakeAll();
    expect(q.ready(0)).toHaveLength(1);
  });

  it('cannot discard an op in flight', () => {
    const q = new OpQueue<number>();
    q.push('a1', 'chat:1', 7);
    q.start('a1');
    expect(q.discard('a1')).toBeUndefined();
    q.finish('a1', { kind: 'no_answer' }, 0);
    expect(q.discard('a1')).toBe(7);
  });
});
