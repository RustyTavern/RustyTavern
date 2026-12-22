// SPDX-License-Identifier: AGPL-3.0-or-later
// Display names and families of backend kinds, shared by the Connections
// page, the prompt inspector and the prompt format settings.
import type { BackendKind, BackendService, Caps } from './types';

export const BACKEND_NAMES: Record<BackendKind, string> = {
  koboldcpp: 'KoboldCpp',
  ollama: 'Ollama',
  llamacpp: 'llama.cpp',
  openai: 'OpenAI-compatible (text)',
  openai_chat: 'OpenAI-compatible (chat)',
  anthropic: 'Anthropic',
  gemini: 'Google Gemini',
  novelai: 'NovelAI',
  horde: 'AI Horde',
};

const SERVICE_NAMES: Record<BackendService, string> = {
  mistral: 'Mistral',
  deepseek: 'DeepSeek',
  xai: 'xAI',
  groq: 'Groq',
  vllm: 'vLLM',
  tabbyapi: 'TabbyAPI',
};

/** What a checked server is: the service by name when it is a known one, else the kind of API. */
export function backendName(c: Pick<Caps, 'kind' | 'service'>): string {
  return (c.service && SERVICE_NAMES[c.service]) ?? BACKEND_NAMES[c.kind] ?? c.kind;
}

/** Chat backends take a list of messages; the instruct format is not used. */
export function isChatKind(k: BackendKind | undefined | null): boolean {
  return k === 'openai_chat' || k === 'anthropic' || k === 'gemini' || k === 'novelai';
}

/** OpenAI-compatible servers can be used either way, except the hosted services that only take chats. */
export function canSwitchStyle(c: Pick<Caps, 'kind' | 'service'>): boolean {
  return (c.kind === 'openai' || c.kind === 'openai_chat') && (!c.service || c.service === 'vllm' || c.service === 'tabbyapi');
}
