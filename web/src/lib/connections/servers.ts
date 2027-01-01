// SPDX-License-Identifier: AGPL-3.0-or-later
// A connection is a server with its address, key and API style. Its profiles
// are the entries of `/api/connections` with the same `server_id`. Pure, so
// it is unit tested.

import type { BackendKind, BackendService, Connection } from '../api/types';

/** The profiles of each server, in the order of the list. Never an empty one. */
export function byServer(list: Connection[]): [Connection, ...Connection[]][] {
  const out = new Map<number, [Connection, ...Connection[]]>();
  for (const c of list) {
    const same = out.get(c.server_id);
    if (same) same.push(c);
    else out.set(c.server_id, [c]);
  }
  return [...out.values()];
}

export const namesOf = (profiles: Connection[]): string => profiles.map((c) => c.name).join(', ');

/** The profiles of the other servers that the server of `c` can become one
 *  with as `kind` and `service`. Keys are never told, so two that both have one may differ. */
export function joinsWith(list: Connection[], c: Connection, kind: BackendKind, service: BackendService | null = c.caps.service ?? null): Connection[] {
  return list.filter(
    (o) => o.server_id !== c.server_id && o.base_url === c.base_url && o.kind === kind && o.has_key === c.has_key && (o.caps.service ?? null) === service,
  );
}

/** How many models a llama.cpp router holds at once and how many its profiles
 *  use, when that is more: it then has to switch between them. */
export function switching(profiles: Connection[]): { count: number; used: number } | null {
  const count = profiles[0]?.caps.max_loaded;
  const used = new Set(profiles.map((c) => c.caps.model)).size;
  return count && used > count ? { count, used } : null;
}
