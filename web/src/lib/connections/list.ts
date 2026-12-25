// SPDX-License-Identifier: AGPL-3.0-or-later
import { http } from '../api/http';
import type { Connection } from '../api/types';
import { app, errText } from '../app.svelte';

/** The connections to pick from. None, and a note why, when they can't be read. */
export async function connectionList(): Promise<Connection[]> {
  try {
    return await http.get<Connection[]>('/api/connections');
  } catch (e) {
    app.toast(errText(e), 'error');
    return [];
  }
}
