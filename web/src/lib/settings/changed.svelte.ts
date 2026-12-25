// SPDX-License-Identifier: AGPL-3.0-or-later
// Takes a changed setting back to its built-in value, and undoes that. Both
// start from the revision that was seen, so a change made elsewhere meanwhile
// is shown and not overwritten.

import { http, newOpId } from '../api/http';
import { app, errText } from '../app.svelte';
import { unread } from '../chat/unread.svelte';
import { t } from '../i18n/index.svelte';
import { fontSettings } from '../theme/look.svelte';
import type { Change } from './pages';
import { ScopeSettings } from './scope.svelte';
import type { Stored } from './stored';

type Values = Record<string, unknown>;

/** What was done: true, or why not. After `failed` it can be tried again. */
type Outcome = true | 'conflict' | 'failed';

/** Saves keys of all chats, and keeps the pages current when another change came first. */
async function save(values: Values, base: Record<string, number>): Promise<number[] | Exclude<Outcome, true>> {
  const revs = await new ScopeSettings('user').save(values, base);
  if (revs === 'conflict') await app.loadSettings();
  return revs ?? 'failed';
}

/** Takes the value on this device away; gives the way back. */
function resetDevice(part: NonNullable<Stored['device']>): () => Promise<Outcome> {
  if (part === 'notify') {
    void unread.setNotify(false);
    return async () => (await unread.setNotify(true)) || 'failed';
  }
  const { family, size } = fontSettings.fonts[part];
  fontSettings.setFamily(part, '');
  fontSettings.setSize(part, null);
  return async () => {
    fontSettings.setFamily(part, family);
    fontSettings.setSize(part, size);
    return true;
  };
}

async function startAgain({ path, folder }: NonNullable<Stored['start']>): Promise<Outcome> {
  try {
    await http.post(path, { op_id: newOpId(), folder: app.userSettings[folder]?.value ?? '' });
    await app.loadSettings();
    return true;
  } catch (e) {
    app.toast(errText(e), 'error');
    return 'failed';
  }
}

/** Takes the stored value away; gives the way back, or null when it was not taken away. */
async function clear(id: string, stored: Stored): Promise<(() => Promise<Outcome>) | null> {
  const { device, start } = stored;
  if (device) return resetDevice(device);
  const before = $state.snapshot(app.userSettings);
  const values = stored.clear?.(before) ?? { [id]: null };
  const keys = Object.keys(values);
  const revs = await save(values, Object.fromEntries(keys.map((k) => [k, before[k]?.rev ?? 0])));
  if (!Array.isArray(revs)) return null;
  if (start) return () => startAgain(start);
  return async () => {
    const back = keys.filter((k) => before[k]);
    const done = await save(
      Object.fromEntries(back.map((k) => [k, before[k]!.value])),
      Object.fromEntries(back.map((k) => [k, revs[keys.indexOf(k)] ?? 0])),
    );
    return Array.isArray(done) || done;
  };
}

/** Resets a setting and offers to undo that. False when it was not reset. */
export async function resetSetting({ setting }: Change): Promise<boolean> {
  const undo = await clear(setting.id, setting.stored);
  if (!undo) return false;
  // The value is only here now, so a failed undo can be tried again.
  const offer = (): unknown =>
    app.toast(t('settings.overview.wasReset', { name: setting.name() }), 'info', {
      label: t('common.action.undo'),
      run: async () => (await undo()) === 'failed' && offer(),
    });
  offer();
  return true;
}
