// SPDX-License-Identifier: AGPL-3.0-or-later
// What the Connections page shows for a checked server and what it sends to
// add it. Kept free of the DOM so the rules are unit tested.
import { backendName } from '../api/backends';
import type { Caps, CreateConnection, Probed } from '../api/types';

/** One line describing a server: kind, model, context size. */
export function capsSummary(c: Caps): string {
  const bits: string[] = [backendName(c)];
  if (c.model) bits.push(c.model);
  if (c.context_length) bits.push(`${c.context_length.toLocaleString()} tokens of context`);
  if (c.vision) bits.push('sees images');
  if (!c.can_stream) bits.push('no streaming');
  return bits.join(' · ');
}

/** The model a new connection starts with: the loaded one, else the first listed. */
export function defaultModel(c: Caps): string {
  return c.model ?? c.models?.[0] ?? '';
}

export interface AddForm {
  /** The address as typed; used only when the server was not checked. */
  url: string;
  name: string;
  model: string;
  apiKey: string;
}

/** The request that adds a checked server. Empty optional fields are left out so the server picks its defaults. */
export function createBody(opId: string, form: AddForm, probed: Probed | null): CreateConnection {
  const body: CreateConnection = { op_id: opId, url: probed?.base_url ?? form.url };
  if (form.name.trim()) body.name = form.name.trim();
  if (form.model) body.model = form.model;
  if (form.apiKey.trim()) body.api_key = form.apiKey.trim();
  if (probed) body.kind = probed.caps.kind;
  if (probed?.caps.service) body.service = probed.caps.service;
  return body;
}
