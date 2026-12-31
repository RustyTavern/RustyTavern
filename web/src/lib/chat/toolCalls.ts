// SPDX-License-Identifier: AGPL-3.0-or-later
// The tool calls of a reply (EXT-03): reading them out of a message, and
// answering one that asks.

import { app, errText } from '../app.svelte';
import { ApiError, http, newOpId } from '../api/http';
import type { AnswerToolCall, Entry, Message, Tool, ToolCallPart, ToolCallState, ToolPermission, ToolResultPart } from '../api/types';
import { t } from '../i18n/index.svelte';

export interface ShownCall {
  call: ToolCallPart;
  result: string | null;
}

function read<T>(content: string): T | null {
  try {
    return JSON.parse(content) as T;
  } catch {
    return null;
  }
}

/** The calls of a message with their results, in the order they were made.
 *  Only a reply that is still being written can ask or run: in a copied chat
 *  the job that would go on does not exist. */
export function callsOf(m: Pick<Message, 'parts' | 'status'>): ShownCall[] {
  const live = m.status === 'streaming' || m.status === 'queued';
  const results = new Map<number, string>();
  for (const p of m.parts) {
    const r = p.kind === 'tool_result' ? read<ToolResultPart>(p.content) : null;
    if (r) results.set(r.step, r.text);
  }
  return m.parts.flatMap((p) => {
    const call = p.kind === 'tool_call' ? read<ToolCallPart>(p.content) : null;
    if (!call) return [];
    return [{ call: { ...call, state: live ? call.state : settled(call.state) }, result: results.get(call.step) ?? null }];
  });
}

function settled(s: ToolCallState): ToolCallState {
  if (s === 'asking' || s === 'allowed') return 'refused';
  return s === 'running' ? 'may_have_run' : s;
}

const BUILT_IN = {
  roll_dice: { name: 'chat.tools.name.rollDice', about: 'chat.tools.about.rollDice' },
  ask_user: { name: 'chat.tools.name.askUser', about: 'chat.tools.about.askUser' },
  current_time: { name: 'chat.tools.name.currentTime', about: 'chat.tools.about.currentTime' },
  load_skill: { name: 'chat.tools.name.loadSkill', about: 'chat.tools.about.loadSkill' },
} as const;

function builtIn(tool: string): (typeof BUILT_IN)[keyof typeof BUILT_IN] | undefined {
  return Object.hasOwn(BUILT_IN, tool) ? BUILT_IN[tool as keyof typeof BUILT_IN] : undefined;
}

/** A tool's name for people; one an extension brings has its own. */
export function toolName(tool: string, label: string): string {
  const own = builtIn(tool);
  return own ? t(own.name) : label || tool;
}

/** What all chats let the model do with a tool. */
export function toolPermission(tool: Pick<Tool, 'name' | 'question'>, entries: Record<string, Entry>): ToolPermission {
  const v = entries[`tool.${tool.name}`]?.value;
  if (v !== 'always' && v !== 'ask') return 'off';
  // A tool that asks you something needs no leave to ask first.
  return tool.question ? 'always' : v;
}

export function toolAbout(tool: string, description: string): string {
  const own = builtIn(tool);
  return own ? t(own.about) : description;
}

/** The arguments as short text: `dice: 2d6`. */
export function argumentsText(a: unknown): string {
  if (typeof a === 'string') return a;
  if (a === null || typeof a !== 'object') return JSON.stringify(a);
  return Object.entries(a)
    .map(([k, v]) => `${k}: ${typeof v === 'string' ? v : JSON.stringify(v)}`)
    .join('\n');
}

/** `answer` is for a call that is a question. False when the server did not
 *  take it. */
export async function answerCall(step: number, allow: boolean, answer?: string): Promise<boolean> {
  try {
    await http.post(`/api/tools/calls/${step}/answer`, { op_id: newOpId(), allow, answer } satisfies AnswerToolCall);
    return true;
  } catch (e) {
    const taken = e instanceof ApiError && e.code === 'conflict';
    app.toast(taken ? t('chat.tools.answered') : errText(e), taken ? 'info' : 'error');
    return false;
  }
}
