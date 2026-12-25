// SPDX-License-Identifier: AGPL-3.0-or-later
// Presets (PRM-06): the picker's grouping and the prompt list of a chat
// completion preset. The prompt order is SillyTavern's own `prompt_order`,
// so it exports as is; the sections prompt entries are grouped into are
// RustyTavern's layout (`layout/prompt_sections`), each starting at one
// entry and running to the next section.

import type { Key } from '../i18n/index.svelte';

export interface PresetSummary {
  id: number;
  kind: string;
  name: string;
  rev: number;
  section: string;
}

export interface Preset extends PresetSummary {
  data: Record<string, unknown>;
  layout: Record<string, unknown>;
  /** Revision of each key edited so far; a missing key is at 0. */
  revs: Record<string, number>;
}

export interface Group<T> {
  section: string;
  items: T[];
}

/** Presets matching every word of `query` (name or section), grouped by
 *  section: presets in no section first, then sections by name. */
export function groupPresets<T extends PresetSummary>(presets: T[], query = ''): Group<T>[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const hits = presets.filter((p) => {
    const text = `${p.name} ${p.section}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
  const by = new Map<string, T[]>();
  for (const p of hits) {
    const list = by.get(p.section) ?? [];
    list.push(p);
    by.set(p.section, list);
  }
  const cmp = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: 'base' });
  return [...by.keys()]
    .sort((a, b) => (a === '' ? -1 : b === '' ? 1 : cmp(a, b)))
    .map((section) => ({ section, items: by.get(section)!.slice().sort((a, b) => cmp(a.name, b.name)) }));
}

/** Every section name in use, sorted. */
export function sectionNames(presets: PresetSummary[]): string[] {
  return [...new Set(presets.map((p) => p.section).filter(Boolean))].sort((a, b) => a.localeCompare(b));
}

export interface OrderItem {
  identifier: string;
  enabled: boolean;
}

export interface PromptSection {
  id: string;
  name: string;
  /** The first entry in the section; `null` when it has none yet. */
  at: string | null;
}

export type Row = { kind: 'section'; section: PromptSection } | { kind: 'entry'; item: OrderItem };

interface OrderList {
  character_id?: unknown;
  order?: unknown;
}

/** SillyTavern keeps one order per character id; 100001 is the one its
 *  prompt manager uses for every character, so that one is edited. */
function slot(doc: Record<string, unknown>): number {
  const lists = Array.isArray(doc.prompt_order) ? (doc.prompt_order as OrderList[]) : [];
  const i = lists.findIndex((l) => l?.character_id === 100001);
  return i >= 0 ? i : lists.length ? 0 : -1;
}

/** The prompt order being edited. A preset without one lists its prompts
 *  in file order, all on. */
export function promptOrder(doc: Record<string, unknown>): OrderItem[] {
  const i = slot(doc);
  if (i >= 0) {
    const order = (doc.prompt_order as OrderList[])[i]?.order;
    if (Array.isArray(order)) {
      return order
        .filter((o): o is { identifier: string; enabled?: unknown } => typeof o?.identifier === 'string')
        .map((o) => ({ identifier: o.identifier, enabled: o.enabled !== false }));
    }
  }
  const prompts = Array.isArray(doc.prompts) ? (doc.prompts as { identifier?: unknown }[]) : [];
  return prompts.filter((p) => typeof p?.identifier === 'string').map((p) => ({ identifier: p.identifier as string, enabled: true }));
}

/** The `prompt_order` value with `order` in place of the edited list. Other
 *  fields of each order entry are kept. */
export function withOrder(doc: Record<string, unknown>, order: OrderItem[]): unknown[] {
  // A JSON copy, not structuredClone: the document may be reactive state.
  const lists: OrderList[] = Array.isArray(doc.prompt_order) ? JSON.parse(JSON.stringify(doc.prompt_order)) : [];
  const i = slot(doc);
  const old = i >= 0 && Array.isArray(lists[i]?.order) ? (lists[i]!.order as Record<string, unknown>[]) : [];
  const merged = order.map((o) => ({ ...(old.find((x) => x?.identifier === o.identifier) ?? {}), identifier: o.identifier, enabled: o.enabled }));
  if (i >= 0) lists[i] = { ...lists[i], order: merged };
  else lists.push({ character_id: 100001, order: merged });
  return lists;
}

export function promptSections(layout: Record<string, unknown>): PromptSection[] {
  const v = layout.prompt_sections;
  if (!Array.isArray(v)) return [];
  return v
    .filter((s): s is PromptSection => typeof s?.id === 'string' && typeof s?.name === 'string')
    .map((s) => ({ id: s.id, name: s.name, at: typeof s.at === 'string' ? s.at : null }));
}

/** The flat list the editor shows: entries in order, each section header
 *  before the entry it starts at, empty sections last. */
export function toRows(order: OrderItem[], sections: PromptSection[]): Row[] {
  const placed = new Set<string>();
  const rows: Row[] = [];
  for (const item of order) {
    for (const s of sections) {
      if (s.at === item.identifier && !placed.has(s.id)) {
        rows.push({ kind: 'section', section: s });
        placed.add(s.id);
      }
    }
    rows.push({ kind: 'entry', item });
  }
  for (const s of sections) if (!placed.has(s.id)) rows.push({ kind: 'section', section: { ...s, at: null } });
  return rows;
}

/** Back from rows: the order, and each section starting at the entry after
 *  its header. */
export function fromRows(rows: Row[]): { order: OrderItem[]; sections: PromptSection[] } {
  const order: OrderItem[] = [];
  const sections: PromptSection[] = [];
  rows.forEach((r, i) => {
    if (r.kind === 'entry') {
      order.push({ ...r.item });
      return;
    }
    const next = rows[i + 1];
    sections.push({ ...r.section, at: next?.kind === 'entry' ? next.item.identifier : null });
  });
  return { order, sections };
}

/** Row indexes of a block: a section header and its entries, or one entry. */
export function block(rows: Row[], i: number): [number, number] {
  if (rows[i]?.kind !== 'section') return [i, i + 1];
  let end = i + 1;
  while (end < rows.length && rows[end]!.kind === 'entry') end++;
  return [i, end];
}

/** The entries in the section whose header is at `i`. */
export function members(rows: Row[], i: number): OrderItem[] {
  const [start, end] = block(rows, i);
  return rows.slice(start + 1, end).flatMap((r) => (r.kind === 'entry' ? [r.item] : []));
}

/**
 * Moves the row at `from` (with its entries, for a section) so it lands
 * before the row now at `to` (`rows.length` for the end). A section only
 * lands between sections, so it never takes in entries that were not its
 * own; entries before the first section stay in no section.
 */
export function move(rows: Row[], from: number, to: number): Row[] {
  if (to < 0 || from < 0 || from >= rows.length) return rows;
  const [start, end] = block(rows, from);
  if (rows[from]?.kind === 'section') {
    const firstHeader = rows.findIndex((r) => r.kind === 'section');
    if (to < rows.length) {
      to = Math.max(to, firstHeader);
      while (to > firstHeader && rows[to]?.kind !== 'section') to++;
      if (to > rows.length) to = rows.length;
    }
  }
  if (to >= start && to <= end) return rows;
  const moving = rows.slice(start, end);
  const rest = [...rows.slice(0, start), ...rows.slice(end)];
  const at = to > start ? to - moving.length : to;
  return [...rest.slice(0, at), ...moving, ...rest.slice(at)];
}

/** Where "up" and "down" take the row at `i`: the `to` for {@link move}. */
export function stepTarget(rows: Row[], i: number, dir: -1 | 1): number {
  if (rows[i]?.kind === 'entry') return dir < 0 ? i - 1 : i + 2;
  if (dir < 0) {
    for (let j = i - 1; j >= 0; j--) if (rows[j]!.kind === 'section') return j;
    return i;
  }
  const [, end] = block(rows, i);
  if (end >= rows.length) return i;
  return block(rows, end)[1];
}

/** Turns every entry of the section at `i` on or off. */
export function switchSection(rows: Row[], i: number, on: boolean): Row[] {
  const [start, end] = block(rows, i);
  return rows.map((r, j) => (j > start && j < end && r.kind === 'entry' ? { kind: 'entry', item: { ...r.item, enabled: on } } : r));
}

/** Applies one saved key to a preset in place, as the server did (see
 *  `rt_core::preset`): `null` removes it. */
export function applyKey(p: Preset, key: string, value: unknown, rev: number): void {
  const put = (o: Record<string, unknown>, k: string) => {
    if (value === null) delete o[k];
    else o[k] = value;
  };
  if (key.startsWith('layout/')) put(p.layout, key.slice(7));
  else if (key.startsWith('prompts/')) {
    const id = key.slice(8);
    const list = Array.isArray(p.data.prompts) ? (p.data.prompts as { identifier?: unknown }[]) : [];
    const at = list.findIndex((x) => x?.identifier === id);
    if (value === null) {
      if (at >= 0) list.splice(at, 1);
    } else if (at >= 0) list[at] = value as { identifier: string };
    else list.push(value as { identifier: string });
    p.data.prompts = list;
  } else put(p.data, key);
  p.revs[key] = rev;
}

export interface PromptEntry {
  identifier: string;
  name?: string;
  content?: string;
  marker?: boolean;
  [k: string]: unknown;
}

export function promptEntry(doc: Record<string, unknown>, id: string): PromptEntry | undefined {
  const list = Array.isArray(doc.prompts) ? (doc.prompts as PromptEntry[]) : [];
  return list.find((x) => x?.identifier === id);
}

/** Top-level fields with a plain value (text, number, switch), the ones a
 *  generic field editor can show. The prompt list has its own editor. */
export function plainFields(doc: Record<string, unknown>): [string, string | number | boolean][] {
  return Object.entries(doc).filter((e): e is [string, string | number | boolean] => {
    const [k, v] = e;
    return k !== 'name' && (typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean');
  });
}

/** Numbers that were taken out of the document here. An edited key keeps its
 *  revision, so they can still be shown and filled in again. */
export function removedFields(p: Pick<Preset, 'data' | 'revs'>): string[] {
  return Object.keys(p.revs).filter((k) => !(k in p.data) && !k.includes('/') && k !== 'prompt_order');
}

/** Where a prompt entry keeps its tool (PRM-16, `rt_core::preset_tools`). */
export const TOOL_FIELD = 'rustytavern_tool';

/** `declare`: a tool the preset answers. `state`: a call already answered
 *  when the reply starts. `call`: a call every reply starts with. */
export type ToolEntryType = 'declare' | 'state' | 'call';

export interface ToolEntry {
  type: ToolEntryType;
  tool: string;
  description?: string;
  parameters?: Record<string, unknown>;
  arguments?: Record<string, unknown>;
  result?: string;
}

export function toolOf(entry: PromptEntry | undefined): ToolEntry | null {
  const v = entry?.[TOOL_FIELD] as ToolEntry | undefined;
  return v && typeof v === 'object' && ['declare', 'state', 'call'].includes(v.type) ? v : null;
}

export const TOOL_TEXT: Record<ToolEntryType, { title: Key; about: Key }> = {
  declare: { title: 'settings.presets.tools.type.declare', about: 'settings.presets.tools.about.declare' },
  state: { title: 'settings.presets.tools.type.state', about: 'settings.presets.tools.about.state' },
  call: { title: 'settings.presets.tools.type.call', about: 'settings.presets.tools.about.call' },
};

/** The tools this preset answers itself, by name. */
export function answeredTools(doc: Record<string, unknown>): string[] {
  const list = Array.isArray(doc.prompts) ? (doc.prompts as PromptEntry[]) : [];
  const names = list.map(toolOf).filter((x) => x !== null && x.type !== 'call').map((x) => x!.tool);
  return [...new Set(names)];
}

/** A tool name no entry of the preset has yet. */
export function freeToolName(doc: Record<string, unknown>, base: string): string {
  const taken = answeredTools(doc);
  let name = base;
  for (let n = 2; taken.includes(name); n++) name = `${base}_${n}`;
  return name;
}

/** Reads a JSON object someone typed; empty text is an empty object. `null`
 *  when it is something else. */
export function readObject(text: string): Record<string, unknown> | null {
  if (!text.trim()) return {};
  try {
    const v: unknown = JSON.parse(text);
    return v !== null && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}
