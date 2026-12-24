// SPDX-License-Identifier: AGPL-3.0-or-later
// Requests to the model. Each is a job on the server (core rule 4). The app
// queues it, and the answer comes back when it is done.

import { type AppPrompt, call, fault, send } from './port';
import { setInserted, savePrompts } from './save';
import * as s from './state';

let lastToken = 0;

const aborted = () => new DOMException('The request was cancelled', 'AbortError');

async function ask(method: string, params: Record<string, unknown>, signal?: AbortSignal): Promise<string> {
  if (signal?.aborted) throw aborted();
  const token = ++lastToken;
  const stop = () => send('st.cancel', { token });
  signal?.addEventListener('abort', stop, { once: true });
  try {
    return await call<string>(method, { token, ...params });
  } catch (e) {
    throw signal?.aborted ? aborted() : e;
  } finally {
    signal?.removeEventListener('abort', stop);
  }
}

/** Asks with the chat's normal prompt in front. Nothing shows in the chat. */
export function generateQuietPrompt(prompt: string | { quietPrompt?: string }): Promise<string> {
  return ask('st.quiet', { prompt: String((typeof prompt === 'object' ? prompt.quietPrompt : prompt) ?? '') });
}

type PromptMessage = { role: string; content: string };

export const CONNECT_API_MAP = { openai: { selected: 'openai', source: 'openai' } };

/** The JSON in a model's answer, which may stand in a code block or between words. */
export function readJson(text: string): unknown {
  const from = text.search(/[[{]/);
  const to = Math.max(text.lastIndexOf('}'), text.lastIndexOf(']'));
  try {
    return JSON.parse(text.slice(from, to + 1));
  } catch {
    throw fault('the model did not answer with valid JSON');
  }
}

export const ConnectionManagerRequestService = {
  async sendRequest(
    profileId: string,
    prompt: string | PromptMessage[],
    maxTokens: number,
    custom: { signal?: AbortSignal; stream?: boolean } = {},
    override: { json_schema?: { value: unknown } } = {},
  ): Promise<{ content: unknown }> {
    if (custom.stream) throw fault('replies come whole here, so leave out stream');
    const messages = (typeof prompt === 'string' ? [{ role: 'user', content: prompt }] : prompt).map((m) => ({
      role: m.role === 'system' || m.role === 'assistant' ? m.role : 'user',
      content: String(m.content),
    }));
    // Every backend can follow a written request, and few can be held to a schema.
    const schema = override.json_schema?.value;
    if (schema) messages.push({ role: 'user', content: `Answer with one JSON object and nothing else. It must fit this JSON Schema:\n${JSON.stringify(schema)}` });
    const text = await ask('st.request', { connection: Number(profileId), messages, ...(maxTokens > 0 ? { maxTokens: Math.trunc(maxTokens) } : {}) }, custom.signal);
    return { content: schema ? readJson(text) : text };
  },
};

// ---- the chat's prompt, for a request of the extension's own ----------------
// The server builds it, with the card, lore and budget of a normal reply. So
// the functions that would gather its parts here only pass the chosen
// messages on to the last one, which asks for it.

type Sourced = PromptMessage & { source?: s.Mes };

export const setOpenAIMessages = (chat: s.Mes[]): Sourced[] => chat.map((m) => ({ role: m.is_user ? 'user' : 'assistant', content: m.mes, source: m }));

export async function prepareOpenAIMessages({ messages }: { messages: Sourced[] }): Promise<[Sourced[], boolean]> {
  const ids = messages.flatMap((m) => (m.source ? [m.source.rt_id] : []));
  if (ids.length === 0) return [[], false];
  // Not among the arguments, but extensions that let the user pick a
  // connection and a reply length keep them under these names. Without
  // them, the chat's own are used.
  const own = (s.extension_settings[s.info.key] ?? {}) as { profileId?: unknown; maxResponseToken?: unknown };
  const connection = Number(own.profileId);
  const maxTokens = Number(own.maxResponseToken);
  const pieces = await call<{ role: string; content: string; message_id: number | null }[]>('st.prompt', {
    chatId: Number(s.chatId),
    from: ids[0]!,
    to: ids[ids.length - 1]!,
    ...(connection > 0 ? { connection } : {}),
    ...(maxTokens > 0 ? { maxTokens } : {}),
  });
  const out = pieces.map((p): Sourced => {
    const source = p.message_id === null ? undefined : s.chat.find((m) => m.rt_id === p.message_id);
    return { role: p.role === 'character' ? 'assistant' : p.role, content: p.content, ...(source ? { source } : {}) };
  });
  return [out, false];
}

// ---- before a reply --------------------------------------------------------

type Interceptor = (chat: Partial<s.Mes>[], contextSize: number, abort: () => void, type: string) => unknown;

/**
 * Lets the extension add messages to the prompt of the next reply. It gets
 * a copy of the chat up to `before`. What it adds is kept as text after the
 * message in front of it; whatever else it does to the copy has no effect.
 */
export async function intercept(before: number | null, type: string): Promise<void> {
  const fn = s.info.interceptor ? ((globalThis as Record<string, unknown>)[s.info.interceptor] as Interceptor | undefined) : undefined;
  if (typeof fn !== 'function') return;
  const end = before === null ? -1 : s.chat.findIndex((m) => m.rt_id === before);
  const seen = (end < 0 ? s.chat : s.chat.slice(0, end)).filter((m) => !m.is_system);
  const copy = s.copy(seen) as Partial<s.Mes>[];
  await fn(copy, Number.MAX_SAFE_INTEGER, () => undefined, type);
  setInserted(additions(copy));
  await savePrompts();
}

export function additions(chat: Partial<s.Mes>[]): AppPrompt[] {
  const out: AppPrompt[] = [];
  let after: number | undefined;
  for (const m of chat) {
    if (m.rt_id !== undefined) after = m.rt_id;
    else if (after !== undefined && m.mes) out.push({ text: m.mes, role: m.is_system ? 'system' : m.is_user ? 'user' : 'assistant', place: { after } });
  }
  return out;
}
