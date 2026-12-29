// SPDX-License-Identifier: AGPL-3.0-or-later
// What changed between two texts, by word (MEM-06): an update of an entry
// is reviewed next to the text it replaces.

export interface Piece {
  kind: 'same' | 'added' | 'removed';
  text: string;
}

/** Longer changes than this many pairs of words are shown whole, not word by word. */
const MAX_PAIRS = 1_000_000;

const words = (s: string) => s.match(/\s+|[^\s]+/g) ?? [];

function push(out: Piece[], kind: Piece['kind'], text: string): void {
  const last = out[out.length - 1];
  if (!text) return;
  if (last?.kind === kind) last.text += text;
  else out.push({ kind, text });
}

export function changes(before: string, after: string): Piece[] {
  const a = words(before);
  const b = words(after);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const from = a.slice(start, a.length - end);
  const to = b.slice(start, b.length - end);
  const out: Piece[] = [];
  push(out, 'same', a.slice(0, start).join(''));
  if (from.length * to.length > MAX_PAIRS) {
    push(out, 'removed', from.join(''));
    push(out, 'added', to.join(''));
  } else {
    middle(from, to, out);
  }
  push(out, 'same', a.slice(a.length - end).join(''));
  return out;
}

/** Joins changes with nothing but a space between them, so that a phrase
 *  written anew reads as one change and not as pairs of words. */
export function phrases(pieces: readonly Piece[]): Piece[] {
  const out: Piece[] = [];
  let removed = '';
  let added = '';
  const flush = () => {
    push(out, 'removed', removed);
    push(out, 'added', added);
    removed = added = '';
  };
  pieces.forEach((p, i) => {
    if (p.kind === 'removed') removed += p.text;
    else if (p.kind === 'added') added += p.text;
    // Between two changes: a "same" piece never follows another.
    else if (/^[^\S\n]+$/.test(p.text) && i > 0 && i < pieces.length - 1) {
      removed += p.text;
      added += p.text;
    } else {
      flush();
      push(out, 'same', p.text);
    }
  });
  flush();
  return out;
}

/** Shows a mark at each paragraph or line break. Without it a break that was
 *  added or removed looks like the break itself. */
export function markBreaks(text: string): string {
  return text.replace(/\s*\n\s*/g, (gap) => `¶${gap}`);
}

/** The longest common run of words, with what is only on one side between. */
function middle(a: string[], b: string[], out: Piece[]): void {
  const wide = b.length + 1;
  // common[i * wide + j]: how many words a from i and b from j share.
  const common = new Uint32Array((a.length + 1) * wide);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      common[i * wide + j] = a[i] === b[j] ? common[(i + 1) * wide + j + 1]! + 1 : Math.max(common[(i + 1) * wide + j]!, common[i * wide + j + 1]!);
    }
  }
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      push(out, 'same', a[i]!);
      i++;
      j++;
    } else if (j >= b.length || (i < a.length && common[(i + 1) * wide + j]! >= common[i * wide + j + 1]!)) {
      push(out, 'removed', a[i++]!);
    } else {
      push(out, 'added', b[j++]!);
    }
  }
}
