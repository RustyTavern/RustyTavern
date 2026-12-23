// SPDX-License-Identifier: AGPL-3.0-or-later
// The user pressed something an extension added.

import { app, errText } from '../app.svelte';
import { t } from '../i18n/index.svelte';
import { type Owner, registry } from './registry.svelte';

/** How long the message box waits for a command, in ms. */
export const COMMAND_WAIT = 10_000;

const report = (o: Owner, e: unknown) => void app.toast(t('extensions.failed', { name: o.by, error: errText(e) }), 'error');

export async function press(o: Owner, target: string, data: Record<string, unknown>): Promise<void> {
  try {
    await registry.run(o.extension, target, data);
  } catch (e) {
    report(o, e);
  }
}

/**
 * Runs an extension's command. An error soon after goes to the message box;
 * a command that takes longer, such as one that asks the model, frees the
 * box and reports a later error in a toast.
 */
export async function runCommand(name: string, arg: string, chatId: number): Promise<void> {
  const command = registry.commands.find((c) => c.name === name);
  if (!command) return;
  const done = registry.run(command.extension, `command:${name}`, { arg, chatId });
  let handedOver = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  done.catch((e: unknown) => handedOver && report(command, e));
  const enough = new Promise<void>((resolve) => {
    timer = setTimeout(() => {
      handedOver = true;
      resolve();
    }, COMMAND_WAIT);
  });
  try {
    await Promise.race([done, enough]);
  } finally {
    clearTimeout(timer);
  }
}
