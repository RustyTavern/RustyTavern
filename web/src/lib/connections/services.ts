// SPDX-License-Identifier: AGPL-3.0-or-later
// The services the Connections page lists by name (GEN-10). Picking one
// fills in its address and tells the server what to expect there.
import type { BackendKind, BackendService, Connection } from '../api/types';

export interface ServicePreset {
  id: string;
  /** A product name, the same in every language. */
  name: string;
  /** The service's address, when it has one address for everyone. */
  url?: string;
  /** Where the server listens unless told otherwise, as an example. */
  example?: string;
  /** Left out where the server tells the kind by the address. */
  kind?: BackendKind;
  service?: BackendService;
}

export const SERVICES: readonly ServicePreset[] = [
  { id: 'horde', name: 'AI Horde', url: 'https://aihorde.net/api', kind: 'horde' },
  { id: 'anthropic', name: 'Anthropic', url: 'https://api.anthropic.com' },
  { id: 'deepseek', name: 'DeepSeek', url: 'https://api.deepseek.com', service: 'deepseek' },
  { id: 'gemini', name: 'Google Gemini', url: 'https://generativelanguage.googleapis.com' },
  { id: 'groq', name: 'Groq', url: 'https://api.groq.com/openai/v1', service: 'groq' },
  { id: 'mistral', name: 'Mistral', url: 'https://api.mistral.ai/v1', service: 'mistral' },
  { id: 'novelai', name: 'NovelAI', url: 'https://text.novelai.net', kind: 'novelai' },
  { id: 'openai', name: 'OpenAI', url: 'https://api.openai.com/v1' },
  { id: 'openrouter', name: 'OpenRouter', url: 'https://openrouter.ai/api/v1' },
  { id: 'tabbyapi', name: 'TabbyAPI', example: 'http://127.0.0.1:5000/v1', service: 'tabbyapi' },
  { id: 'vllm', name: 'vLLM', example: 'http://127.0.0.1:8000/v1', service: 'vllm' },
  { id: 'xai', name: 'xAI', url: 'https://api.x.ai/v1', service: 'xai' },
];

export function preset(id: string): ServicePreset | undefined {
  return SERVICES.find((s) => s.id === id);
}

/** The host of an address, or nothing for a broken one. */
function hostOf(url: string): string | undefined {
  try {
    return new URL(url).host;
  } catch {
    return undefined;
  }
}

/** Whether the user decides which service a connection is. Hosted ones are known by their address. */
export function canPickService(c: Pick<Connection, 'kind' | 'base_url'>): boolean {
  if (c.kind !== 'openai' && c.kind !== 'openai_chat') return false;
  const host = hostOf(c.base_url);
  return !SERVICES.some((s) => s.url && hostOf(s.url) === host);
}

/** The address box after picking `next`: its address, or what the user typed unless that came from `prev`. */
export function addressFor(next: ServicePreset | undefined, prev: ServicePreset | undefined, typed: string): string {
  if (next?.url) return next.url;
  return typed === prev?.url ? '' : typed;
}
