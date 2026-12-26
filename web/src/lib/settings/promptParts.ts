// SPDX-License-Identifier: AGPL-3.0-or-later
// The order of the prompt's parts and their switches (PRM-18): reading the
// stored list the way the server does (rt-core prompt_parts) and the changes
// a person makes to it. Pure, so it is unit tested.

import type { Event, SettingEvent } from '../api/types';
import type { Key } from '../i18n/index.svelte';

export const ORDER = 'prompt_parts_order';
/** Automatic summaries go on while the summary is switched off. */
export const KEEP_SUMMARIES = 'summary_auto_when_off';

/** The built-in order. */
export const PARTS = [
  'world_info_before',
  'system_prompt',
  'description',
  'personality',
  'scenario',
  'persona',
  'members',
  'world_info_after',
  'examples',
  'memories',
  'summary',
  'history',
  'post_history',
] as const;

export type Part = (typeof PARTS)[number];

export interface PartRow {
  part: Part;
  on: boolean;
}

export const PART_NAMES = {
  world_info_before: 'settings.promptOrder.part.worldInfoBefore',
  system_prompt: 'settings.promptOrder.part.systemPrompt',
  description: 'settings.promptOrder.part.description',
  personality: 'settings.promptOrder.part.personality',
  scenario: 'settings.promptOrder.part.scenario',
  persona: 'settings.promptOrder.part.persona',
  members: 'settings.promptOrder.part.members',
  world_info_after: 'settings.promptOrder.part.worldInfoAfter',
  examples: 'settings.promptOrder.part.examples',
  memories: 'settings.promptOrder.part.memories',
  summary: 'settings.promptOrder.part.summary',
  history: 'settings.promptOrder.part.history',
  post_history: 'settings.promptOrder.part.postHistory',
} as const satisfies Record<Part, Key>;

/** Whether an event can change which order a chat uses. */
export function changesPromptOrder(e: Pick<Event, 'kind' | 'payload'>): boolean {
  if (e.kind === 'preset' || e.kind === 'connection') return true;
  return e.kind === 'setting' && [ORDER, KEEP_SUMMARIES, 'preset', 'connection'].includes((e.payload as SettingEvent).key);
}

const isPart = (v: unknown): v is Part => (PARTS as readonly unknown[]).includes(v);

/**
 * A stored value as every part once, or null when it is no list, which is no
 * order. Unknown names and repeats are skipped. A missing part is on and goes
 * after the one it follows in the built-in order.
 */
export function readOrder(value: unknown): PartRow[] | null {
  if (!Array.isArray(value)) return null;
  const rows: PartRow[] = [];
  for (const item of value as ({ part?: unknown; on?: unknown } | null)[]) {
    const part = item?.part;
    if (isPart(part) && !rows.some((r) => r.part === part)) rows.push({ part, on: item?.on !== false });
  }
  let at = 0;
  for (const part of PARTS) {
    const i = rows.findIndex((r) => r.part === part);
    if (i < 0) rows.splice(at++, 0, { part, on: true });
    else at = i + 1;
  }
  return rows;
}

export const builtIn = (): PartRow[] => PARTS.map((part) => ({ part, on: true }));

/** Moves a part to before `before`, or to the end when that is null. */
export function moveBefore(rows: PartRow[], part: Part, before: Part | null): PartRow[] {
  const row = rows.find((r) => r.part === part);
  if (!row || part === before) return rows;
  const rest = rows.filter((r) => r !== row);
  const at = before === null ? rest.length : rest.findIndex((r) => r.part === before);
  return [...rest.slice(0, at), row, ...rest.slice(at)];
}

/** Moves a part one place up or down. */
export function step(rows: PartRow[], part: Part, dir: -1 | 1): PartRow[] {
  const from = rows.findIndex((r) => r.part === part);
  const to = from + dir;
  const a = rows[from];
  const b = rows[to];
  if (!a || !b) return rows;
  const out = [...rows];
  out[from] = b;
  out[to] = a;
  return out;
}

export function switchPart(rows: PartRow[], part: Part, on: boolean): PartRow[] {
  return rows.map((r) => (r.part === part ? { part, on } : r));
}
