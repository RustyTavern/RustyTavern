// SPDX-License-Identifier: AGPL-3.0-or-later

/** The name variables `{{user}}` and `{{char}}`, and the older `<USER>` and
 *  `<BOT>`, filled in as text is shown. Stored text keeps them, so a chat
 *  follows a renamed or switched persona. */

const NAMES = /\{\{\s*(user|char)\s*\}\}|<(user|bot)>/gi;

export function fillNames(text: string, char: string, user: string): string {
  // A function, so `$&` in a name stays as it is.
  return text.replace(NAMES, (_, macro?: string, tag?: string) => ((macro ?? tag)!.toLowerCase() === 'user' ? user : char));
}
