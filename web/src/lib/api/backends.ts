// SPDX-License-Identifier: AGPL-3.0-or-later
// Display names and families of backend kinds, shared by the Connections
// page, the prompt inspector and the prompt format settings.
import type { BackendKind } from './types';

export const BACKEND_NAMES: Record<BackendKind, string> = {
  koboldcpp: 'KoboldCpp',
  ollama: 'Ollama',
  llamacpp: 'llama.cpp',
  openai: 'OpenAI-compatible (text)',
  openai_chat: 'OpenAI-compatible (chat)',
  anthropic: 'Anthropic',
  gemini: 'Google Gemini',
};

/** Chat backends take a list of messages; the instruct format is not used. */
export function isChatKind(k: BackendKind | undefined | null): boolean {
  return k === 'openai_chat' || k === 'anthropic' || k === 'gemini';
}

/** OpenAI-compatible services can be used either way. */
export function isOpenAiFamily(k: BackendKind | undefined | null): boolean {
  return k === 'openai' || k === 'openai_chat';
}
