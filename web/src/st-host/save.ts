// SPDX-License-Identifier: AGPL-3.0-or-later
// Saving. An extension can save its own key of the settings, of the chat's
// metadata and of a message's `extra`, and the texts it adds to the prompt.

import { type AppPrompt, call, fault, send } from './port';
import * as s from './state';

type Soon = (() => void) & { flush: () => void; drop: () => void };

/** Runs `fn` soon, once for many calls. `flush` runs it now if it waits, `drop` forgets it. */
export function soon(fn: () => void, ms: number): Soon {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const drop = () => {
    clearTimeout(timer);
    timer = undefined;
  };
  const run = () => {
    drop();
    fn();
  };
  const flush = () => void (timer !== undefined && run());
  return Object.assign(() => void (timer ??= setTimeout(run, ms)), { flush, drop });
}

export const saveSettingsDebounced = soon(() => send('st.settings', { value: s.extension_settings[s.info.key] ?? null }), 100);

const own = () => s.chat_metadata[s.info.key] ?? null;
const metadata = () => ({ chatId: Number(s.chatId), value: own() });

export const saveMetadataDebounced = soon(() => {
  if (s.chatId !== undefined) send('st.metadata', metadata());
}, 100);

export async function saveMetadata(): Promise<void> {
  if (s.chatId !== undefined) await call('st.metadata', metadata());
}

/** Everything in a message that is not the extension's own. */
function rest(m: s.Mes): string {
  const { [s.info.key]: _, ...extra } = m.extra ?? {};
  return JSON.stringify([m.name, m.is_user, m.is_system, m.mes, m.send_date, extra]);
}

/**
 * SillyTavern saves the whole chat here. The app saves only this extension's
 * key of each message that changed. Any other change is undone and refused.
 */
export async function saveChat(): Promise<void> {
  const chat = s.chat;
  const ids = [...s.known.keys()];
  let refused = chat.length !== ids.length || chat.some((m, i) => m.rt_id !== ids[i]);
  const changes: { id: number; value: unknown }[] = [];
  const was = [...s.known.values()];
  const now = new Map(chat.map((m) => [m.rt_id, m]));
  const kept = was.map((k) => {
    const old = s.fresh(k);
    const m = now.get(k.id);
    if (!m || rest(m) !== rest(old)) {
      refused = true;
      if (!m) return old;
      const mine = m.extra?.[s.info.key];
      if (mine === undefined) delete old.extra[s.info.key];
      else old.extra[s.info.key] = mine;
      Object.assign(m, old);
    }
    const value = m.extra[s.info.key] ?? null;
    if (JSON.stringify(value) !== JSON.stringify(k.data)) changes.push({ id: k.id, value: s.copy(value) });
    return m;
  });
  if (refused) chat.splice(0, chat.length, ...kept);
  for (const c of changes) {
    await call('st.messageData', c);
    const k = s.known.get(c.id);
    if (k) s.known.set(c.id, { ...k, data: c.value });
  }
  if (refused) throw fault(`only extra.${s.info.key} of a message can be saved; the other changes were undone`);
}

// ---- text in the prompt ----------------------------------------------------

export const extension_prompt_types = { NONE: -1, IN_PROMPT: 0, IN_CHAT: 1, BEFORE_PROMPT: 2 };
const ROLES = ['system', 'user', 'assistant'] as const;

/** Texts after one message, from the function that runs before a reply. */
let inserted: AppPrompt[] = [];

export function setInserted(list: AppPrompt[]): void {
  inserted = list;
}

export async function savePrompts(): Promise<void> {
  if (s.chatId === undefined) return;
  const placed = Object.values(s.extension_prompts)
    .filter((p) => p.position === extension_prompt_types.IN_CHAT && p.value.trim() !== '')
    .map((p): AppPrompt => ({ text: p.value, role: ROLES[p.role] ?? 'system', place: { depth: p.depth } }));
  await call('st.prompts', { chatId: Number(s.chatId), prompts: [...placed, ...inserted] });
}

const promptsSoon = soon(() => void savePrompts().catch((e: Error) => console.error(e.message)), 0);

export function setExtensionPrompt(key: string, value: string, position: number, depth: number, _scan = false, role = 0): void {
  if (value && position !== extension_prompt_types.IN_CHAT && position !== extension_prompt_types.NONE) {
    console.error(`setExtensionPrompt: only IN_CHAT works, so "${key}" is not in the prompt`);
  }
  s.extension_prompts[key] = { value: String(value ?? ''), position, depth: Math.max(0, Math.trunc(Number(depth)) || 0), role };
  promptsSoon();
}

/**
 * Before the chat is replaced. What still waits is saved when another chat
 * comes. When it is this one again, it changed elsewhere and that wins.
 */
export function leave(next: string | undefined): void {
  for (const waiting of [saveMetadataDebounced, promptsSoon]) {
    if (next === s.chatId) waiting.drop();
    else waiting.flush();
  }
}
