// SPDX-License-Identifier: AGPL-3.0-or-later
// The pseudo-locale en-XA: English with accented letters, about 30% longer and
// wrapped in brackets. Text that shows up plain in en-XA bypassed the catalog;
// a layout that breaks in en-XA will break in German.

import { isPlural } from './format';
import type { Message, Tree } from './types';

const ACCENTS: Record<string, string> = {
  a: 'á', b: 'ƀ', c: 'ç', d: 'ð', e: 'é', f: 'ƒ', g: 'ĝ', h: 'ĥ', i: 'í', j: 'ĵ', k: 'ķ', l: 'ļ', m: 'ɱ',
  n: 'ñ', o: 'ó', p: 'þ', q: 'ǫ', r: 'ŕ', s: 'š', t: 'ţ', u: 'ú', v: 'ṽ', w: 'ŵ', x: 'ẋ', y: 'ý', z: 'ž',
  A: 'Á', B: 'Ɓ', C: 'Ç', D: 'Ð', E: 'É', F: 'Ƒ', G: 'Ĝ', H: 'Ĥ', I: 'Í', J: 'Ĵ', K: 'Ķ', L: 'Ļ', M: 'Ṁ',
  N: 'Ñ', O: 'Ó', P: 'Þ', Q: 'Ǫ', R: 'Ŕ', S: 'Š', T: 'Ţ', U: 'Ú', V: 'Ṽ', W: 'Ŵ', X: 'Ẋ', Y: 'Ý', Z: 'Ž',
};

export function pseudoText(s: string): string {
  // Placeholders keep their names so params still fill in.
  const body = s
    .split(/(\{\w+\})/)
    .map((part) => (/^\{\w+\}$/.test(part) ? part : part.replace(/[A-Za-z]/g, (c) => ACCENTS[c] ?? c)))
    .join('');
  const pad = '~'.repeat(Math.ceil(s.length * 0.3));
  return `[${body}${pad}]`;
}

function pseudoMessage(m: Message): Message {
  if (typeof m === 'string') return pseudoText(m);
  return Object.fromEntries(Object.entries(m).map(([k, v]) => [k, pseudoText(v as string)])) as Message;
}

export function pseudoCatalog(tree: Tree): Tree {
  return Object.fromEntries(
    Object.entries(tree).map(([k, v]) => [k, typeof v === 'string' || isPlural(v) ? pseudoMessage(v) : pseudoCatalog(v)]),
  );
}
