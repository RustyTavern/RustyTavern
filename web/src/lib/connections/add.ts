// SPDX-License-Identifier: AGPL-3.0-or-later
// What the Connections page shows for a checked server and what it sends to
// add it. Kept free of the DOM so the rules are unit tested.
import { backendName } from '../api/backends';
import type { BackendKind, Caps, Connection, CreateConnection, Probed } from '../api/types';
import { t } from '../i18n/index.svelte';

/** One line describing a server: kind, model, context size. */
export function capsSummary(c: Caps): string {
  const bits: string[] = [backendName(c)];
  if (c.model) bits.push(c.model);
  if (c.context_length) bits.push(`${c.context_length.toLocaleString()} tokens of context`);
  if (c.vision) bits.push('sees images');
  if (!c.can_stream) bits.push('no streaming');
  return bits.join(' · ');
}

/** KoboldCpp's name for the model it was started with. */
const START_MODEL = 'initial_model';

/** How to start KoboldCpp so that it can load other models. */
export const ADMIN_FLAGS = '--admin --admindir <folder>';

/** A model as the user knows it. */
export function modelName(file: string): string {
  return file === START_MODEL ? t('settings.connections.startModel') : file;
}

/** The server stores at most this many names, so a longer list may be cut. */
const LISTED = 500;

/** Kinds that list all they serve. A llama.cpp router also takes other names for a model, and the AI Horde's list changes by the minute. */
const LISTS_ALL: readonly BackendKind[] = ['ollama', 'openai', 'openai_chat', 'anthropic', 'gemini', 'novelai'];

/** Whether the server has the profile's model no more. A check of one profile brings the new list to all of them, so the list counts too. */
export function modelGone(c: Caps): boolean {
  const models = c.models ?? [];
  if (!c.model || models.includes(c.model)) return false;
  return c.missing === true || (LISTS_ALL.includes(c.kind) && models.length > 0 && models.length < LISTED);
}

/** What is wrong with a profile's model, if anything. One that was gone is limited until it is checked itself, also when the list has it again. */
export function modelNote(c: Caps): string | undefined {
  const model = c.model ?? '';
  if (modelGone(c)) return t('settings.connections.modelGone', { model });
  return c.missing ? t('settings.connections.modelBack', { model }) : undefined;
}

/** The models to pick from for a connection, `''` for whatever KoboldCpp has loaded. Empty when there is no choice,
 *  unless `single` asks for a lone model too. `picked` stays in the list when it is gone, so it is not shown as another one. */
export function modelOptions(c: Caps, picked = '', single = false): { value: string; label: string }[] {
  const models = c.models ?? [];
  const keeps = c.kind === 'koboldcpp' || c.router || modelGone(c);
  const files = keeps && picked && !models.includes(picked) ? [picked, ...models] : models;
  if (c.kind !== 'koboldcpp') return files.length > 1 || single ? files.map((m) => ({ value: m, label: m })) : [];
  if (files.length === 0) return [];
  return [{ value: '', label: t('settings.connections.loadedModel') }, ...files.map((m) => ({ value: m, label: modelName(m) }))];
}

/** The model a connection uses, as a value of [`modelOptions`]. */
export function pickedModel(c: Connection): string {
  return (c.kind === 'koboldcpp' ? c.load_model : c.caps.model) ?? '';
}

/** The model a new connection starts with: the loaded one, else the first listed. */
export function defaultModel(c: Caps): string {
  if (c.kind === 'koboldcpp') return '';
  return c.model ?? c.models?.[0] ?? '';
}

export interface AddForm {
  /** The address as typed; used only when the server was not checked. */
  url: string;
  name: string;
  model: string;
  apiKey: string;
  /** For KoboldCpp's admin calls. */
  adminPassword: string;
}

/** The request that adds a checked server. Empty optional fields are left out so the server picks its defaults. */
export function createBody(opId: string, form: AddForm, probed: Probed | null): CreateConnection {
  const body: CreateConnection = { op_id: opId, url: probed?.base_url ?? form.url };
  if (form.name.trim()) body.name = form.name.trim();
  if (form.model) body.model = form.model;
  if (form.apiKey.trim()) body.api_key = form.apiKey.trim();
  if (form.adminPassword && probed?.caps.kind === 'koboldcpp') body.admin_password = form.adminPassword;
  if (probed) body.kind = probed.caps.kind;
  if (probed?.caps.service) body.service = probed.caps.service;
  return body;
}
