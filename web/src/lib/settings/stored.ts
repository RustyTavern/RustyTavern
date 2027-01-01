// SPDX-License-Identifier: AGPL-3.0-or-later
// What the list of settings (pages.ts) knows about a setting's own value: the
// words for one that is not the built-in one, and how to take it away. Pure
// apart from the texts, so it is unit tested.

import type { Connection, Entry } from '../api/types';
import { t } from '../i18n/index.svelte';
import { isGeneric, SIZES, type Fonts, type Part } from '../theme/fonts';
import { BUILT_IN, changedValue, UNITS, unsetting, type Field } from './generationFields';
import { isChanged, levelName, longChats, recallLevel, ROWS, type LongChatKey } from './longChats';

type Entries = Record<string, Entry>;

/** Everything a value is read from. */
export interface Known {
  /** The settings for all chats. */
  entries: Entries;
  /** Null until the names are here. */
  connections: Pick<Connection, 'id' | 'name'>[] | null;
  /** Kept on this device, not in the account. */
  fonts: Fonts;
  notify: boolean;
}

export interface Stored {
  /** The value in words, or null when it is the built-in one. */
  text: (k: Known) => string | null;
  /** The changes that take it away. Without this, the setting's id is its only key. */
  clear?: (entries: Entries) => Record<string, unknown>;
  /** Where the server turns it on again: it refuses that as a plain setting. */
  start?: { path: string; folder: string };
  /** Kept on this device, by the part that `changed.svelte.ts` names. */
  device?: 'notify' | Part;
}

/** `DEFAULT_ROUNDS` in crates/rt-engine/src/tools.rs. */
export const TOOL_ROUNDS = BUILT_IN.toolRounds;
/** Days between two looks for card updates. */
export const CHECK_DAYS = 7;

const LONGEST = 80;

/** One line of a long text. */
export function shorten(text: string): string {
  const all = [...text.replace(/\s+/g, ' ').trim()];
  return all.length > LONGEST ? `${all.slice(0, LONGEST - 1).join('').trimEnd()}…` : all.join('');
}

const onOff = (on: boolean) => (on ? t('settings.row.on') : t('settings.row.off'));

/** A setting with one key, read by `text`. */
export const stored = (key: string, text: (value: unknown, k: Known) => string | null): Stored => ({
  text: (k) => {
    const value = k.entries[key]?.value;
    return value === undefined || value === null ? null : text(value, k);
  },
  clear: () => ({ [key]: null }),
});

/** An on/off setting that is `builtIn` when nothing is stored. */
export const flag = (key: string, builtIn = false): Stored => stored(key, (v) => (v === !builtIn ? onOff(!builtIn) : null));

export const count = (key: string, builtIn: number): Stored => stored(key, (v) => (typeof v === 'number' && v !== builtIn ? String(v) : null));

/** A copy kept as files, which only the server's own call can turn on. */
export const files = (key: string, folder: string, path: string): Stored => ({ ...flag(key), start: { path, folder } });

export const field = (f: Field): Stored => ({
  text: ({ entries }) => {
    const v = changedValue(entries, f);
    if (v === null) return null;
    if (typeof v === 'boolean') return onOff(v);
    return f.unit ? `${String(v)} ${t(UNITS[f.unit])}` : shorten(String(v));
  },
  clear: (entries) => unsetting(entries, f.key),
});

export const longChat = (key: LongChatKey): Stored => ({
  text: ({ entries, connections }) => {
    if (!isChanged(key, entries)) return null;
    const { control } = ROWS[key];
    const v = longChats({}, entries)[key];
    if (typeof v === 'boolean') return onOff(v);
    if (control.kind === 'level') return levelName(recallLevel(v));
    if (control.kind === 'place') return v === 'depth' ? t('summary.atDepth') : t('summary.beforeHistory');
    if (control.kind === 'connection') return connections ? (connections.find((c) => c.id === v)?.name ?? t('settings.overview.gone')) : '…';
    if (control.kind === 'count') {
      if (control.off && v === 0) return t('settings.row.off');
      return control.unit ? `${String(v)} ${control.unit()}` : String(v);
    }
    return shorten(String(v));
  },
});

export const font = (part: Part): Stored => ({
  text: ({ fonts }) => {
    const { family, size } = fonts[part];
    const said = [
      family && (isGeneric(family) ? t(`settings.appearance.fonts.${family}`) : shorten(family)),
      size !== null && size !== SIZES[part].normal && `${size} px`, // i18n-ignore: a unit
    ].filter(Boolean);
    return said.length ? said.join(', ') : null;
  },
  device: part,
});

export const notify: Stored = { text: (k) => (k.notify ? onOff(true) : null), device: 'notify' };
