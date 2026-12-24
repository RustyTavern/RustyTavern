// SPDX-License-Identifier: AGPL-3.0-or-later
// The parts of the card creator (extensions/card-creator) that need no
// screen: reading answers, filing them, and its storage. Clicking through it
// is in e2e/tests/card-creator.spec.ts.

import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { askForCard, askForField, askForReply, cardOf, choose, fileAnswer, readField, readFindings, readParts, readQuestions, records, tagsOf } from '../../../../extensions/card-creator/main.js';
import { start } from '../../../../sdk/ui/runtime.js';

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

const field = (text = '') => ({ text, before: null as string | null, versions: [] as { text: string; side: number; round: string }[], tell: '', rounds: 0 });
const draft = (texts: Record<string, string> = {}): any => ({
  made: 1, deletedAt: null, versus: false, asked: [], error: '', findings: null, saved: null, questions: [],
  idea: { concept: 'A tired ferryman', name: '', tone: 'Any', setting: '', pov: 'third-past', length: 'short' },
  fields: Object.fromEntries(['name', 'description', 'personality', 'scenario', 'first_mes', 'mes_example', 'creator_notes', 'tags', ...Object.keys(texts)].map((k) => [k, field(texts[k])])),
});
const asked = (kind: string, more = {}): any => ({ token: 'aaaaaa', at: 0, kind, what: 'x', ...more });

test('a card is read whatever the model puts around the markers', () => {
  const answer = '```\n**[[name]]**\n"Oren"\n\n## [[Description]]: He rows.\nStill.\n[[First message]]\nOren looks up.\n[[nonsense]]\nx\n[[tags]]\n\n```';
  expect(readParts(answer)).toEqual([
    { key: 'name', text: '"Oren"' },
    { key: 'description', text: 'He rows.\nStill.' },
    { key: 'first_mes', text: 'Oren looks up.' },
  ]);
  expect(readField('name', '**Oren**\nA fine name.')).toBe('Oren');
  expect(readField('scenario', 'Scenario: A river.')).toBe('A river.');
  expect(readField('scenario', '[[name]]\nOren\n[[scenario]]\nA river.')).toBe('A river.');
  expect(readQuestions('Sure!\n1. Who hurt him?\n- **What does he want?**')).toEqual(['Who hurt him?', 'What does he want?']);
  expect(tagsOf('#river, tired,\nriver, ')).toEqual(['river', 'tired']);
});

test('an answer without markers is kept and explained', () => {
  const d = draft();
  fileAnswer(d, asked('card'), 'Oren is a ferryman.');
  expect(d.fields.description.versions[0].text).toBe('Oren is a ferryman.');
  expect(d.error).toContain('did not mark');
});

test('a check is read, and nonsense is not taken for a clean card', () => {
  expect(readFindings('[[scenario]]\nProblem: It is winter.\nFix: Say summer.\n\n[[description]]\n**Problem:** Two ages')).toEqual([
    { field: 'scenario', problem: 'It is winter.', fix: 'Say summer.' },
    { field: 'description', problem: 'Two ages', fix: '' },
  ]);
  expect(readFindings('OK.')).toEqual([]);
  expect(readFindings('As a language model')).toBeNull();
});

test('versions wait for a choice, and a round has only its own', () => {
  const d = draft({ scenario: 'A river.' });
  fileAnswer(d, asked('field', { field: 'scenario', round: 'r1' }), 'A lake.');
  expect(cardOf(d).scenario).toBe('A river.');
  fileAnswer(d, asked('field', { field: 'scenario', round: 'r2', side: 1 }), 'A sea.');
  fileAnswer(d, asked('field', { field: 'scenario', round: 'r2', side: 0 }), 'A bog.');
  expect(d.fields.scenario.versions.map((v: any) => v.text)).toEqual(['A bog.', 'A sea.']);
  choose(d.fields.scenario, 'A sea.');
  expect(d.fields.scenario).toMatchObject({ text: 'A sea.', before: 'A river.', versions: [], rounds: 1 });
  // An empty answer takes nothing away.
  fileAnswer(d, asked('field', { field: 'scenario' }), '  ');
  expect(d.fields.scenario.text).toBe('A sea.');
  expect(d.error).toContain('nothing');
});

test('answers to questions survive more questions', () => {
  const d = draft();
  d.questions = [{ q: 'Who?', a: 'His brother' }, { q: 'Why?', a: '' }];
  fileAnswer(d, asked('questions'), 'Who?\nWhere?');
  expect(d.questions).toEqual([{ q: 'Who?', a: 'His brother' }, { q: 'Where?', a: '' }]);
});

test('two versions are asked for differently, and a redo says what to change', () => {
  const d = { ...draft({ name: 'Oren', scenario: 'A river.' }), versus: true };
  expect(askForCard(d, 0).messages[1]?.content).not.toBe(askForCard(d, 1).messages[1]?.content);
  const redo = askForField(d, 'scenario', 0, 'Colder').messages[1]?.content ?? '';
  expect(redo).toContain('What to do differently: Colder');
  expect(redo).toContain('[[name]]\nOren');
  expect(redo).toContain('A river.');
});

test('a test chat sends the card with names in place', () => {
  const d = draft({ name: 'Oren', description: '{{char}} rows {{user}}.' });
  const c: any = { messages: [{ who: 'char', text: 'Hello {{User}}.' }, { who: 'user', text: '$& hi' }], user: 'Ada', say: '', asked: [], error: '', deletedAt: null };
  const { messages } = askForReply(d, c);
  expect(messages[0]?.content).toContain('Oren rows Ada.');
  expect(messages.slice(1)).toEqual([{ role: 'assistant', content: 'Hello Ada.' }, { role: 'user', content: '$& hi' }]);
});

/** Storage as the server keeps it, with one reader's revisions. */
function storage() {
  const server = new Map<string, { value: any; rev: number }>();
  const seen = new Map<string, number>();
  const heard: ((c: { key: string }) => void)[] = [];
  const state = { offline: false, sets: 0 };
  const online = () => {
    if (state.offline) throw Object.assign(new Error('no server'), { code: 'offline' });
  };
  const elsewhere = (key: string, value: any) => {
    server.set(key, { value, rev: (server.get(key)?.rev ?? 0) + 1 });
  };
  const api: any = {
    async get(key: string) {
      online();
      seen.set(key, server.get(key)?.rev ?? 0);
      return structuredClone(server.get(key)?.value ?? null);
    },
    async list() {
      for (const [k, { rev }] of server) seen.set(k, rev);
      return Object.fromEntries([...server].map(([k, { value }]) => [k, structuredClone(value)]));
    },
    async set(key: string, value: any) {
      online();
      state.sets++;
      if ((seen.get(key) ?? 0) !== (server.get(key)?.rev ?? 0)) throw Object.assign(new Error('changed'), { code: 'conflict' });
      elsewhere(key, structuredClone(value));
      seen.set(key, server.get(key)!.rev);
      for (const fn of heard) fn({ key });
    },
    onChange: (fn: any) => void heard.push(fn),
  };
  return { api, state, server, elsewhere };
}

test('a change lands on top of what another tab saved meanwhile', async () => {
  const s = storage();
  s.elsewhere('draft.a', { one: 0, two: 0 });
  const r = records(s.api, () => {});
  await r.load();
  s.elsewhere('draft.a', { one: 0, two: 2 });
  const saved = r.change('draft.a', (v) => void (v.one = 1));
  expect(r.get('draft.a').one).toBe(1);
  await vi.runAllTimersAsync();
  await saved;
  expect(s.server.get('draft.a')?.value).toEqual({ one: 1, two: 2 });
  expect(r.get('draft.a')).toEqual({ one: 1, two: 2 });
});

test('changes made offline are kept and saved later, in order and once', async () => {
  const s = storage();
  s.elsewhere('draft.a', { log: [] });
  const r = records(s.api, () => {});
  await r.load();
  s.state.offline = true;
  void r.change('draft.a', (v) => void v.log.push(1));
  await vi.advanceTimersByTimeAsync(100);
  expect(r.failing()).toBe('no server');
  void r.change('draft.a', (v) => void v.log.push(2));
  s.state.offline = false;
  await vi.runAllTimersAsync();
  expect(s.server.get('draft.a')?.value).toEqual({ log: [1, 2] });
  expect(r.failing()).toBe('');
  // One right after the last write is not forgotten.
  await r.change('draft.a', (v) => void v.log.push(3));
  await r.change('draft.a', (v) => void v.log.push(4));
  expect(s.server.get('draft.a')?.value).toEqual({ log: [1, 2, 3, 4] });
});

test('two tabs that file the same answer file it once', async () => {
  const s = storage();
  s.elsewhere('draft.a', { asked: ['t'], log: [] });
  const tabs = [records(s.api, () => {}), records({ ...s.api }, () => {})];
  for (const r of tabs) await r.load();
  const file = (v: any) => {
    if (!v.asked.includes('t')) return;
    v.asked = [];
    v.log.push('answer');
  };
  for (const r of tabs) void r.change('draft.a', file);
  await vi.runAllTimersAsync();
  expect(s.server.get('draft.a')?.value.log).toEqual(['answer']);
});

test('the token estimate is the one of the server', async () => {
  vi.useRealTimers();
  const { port1, port2 } = new MessageChannel();
  const got = await new Promise<number[]>((done) => {
    start(port2, { id: 'x', version: '1.0.0', sdk: '0.1.2' }, async () => ({ default: (rt: any) => done(['', 'abc', 'four score', 'é…'].map(rt.model.estimateTokens)) }));
  });
  port1.close();
  // `rt_prompt::estimate_tokens`: two sevenths of the bytes, rounded up.
  expect(got).toEqual([0, 1, 3, 2]);
});
