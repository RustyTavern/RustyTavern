// SPDX-License-Identifier: AGPL-3.0-or-later
// Marking search words in snippets. Pure, so it is unit tested.

/** The words of a query to mark in snippets: no `-excluded` words, no quotes. */
export function highlightTerms(q: string): string[] {
  const out: string[] = [];
  const phrase = /"([^"]+)"/g;
  let m: RegExpExecArray | null;
  while ((m = phrase.exec(q))) out.push(m[1]!.trim());
  for (const w of q.replace(phrase, ' ').split(/\s+/)) {
    const t = w.replace(/^["']+|["'*]+$/g, '');
    if (t && !t.startsWith('-') && !/^(AND|OR|NOT)$/.test(t)) out.push(t);
  }
  return out.filter((t) => t.length > 0);
}

/** Text the server finds anywhere, not only at the start of a word. */
const CJK = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Bopomofo}]/u;

/** Splits text into plain and matched pieces; words match as prefixes (anywhere in Chinese, Japanese and Korean), case ignored. */
export function marks(text: string, terms: string[]): { text: string; hit: boolean }[] {
  if (!terms.length) return [{ text, hit: false }];
  const esc = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).sort((a, b) => b.length - a.length);
  const re = new RegExp(`(${esc.join('|')})`, 'giu');
  const out: { text: string; hit: boolean }[] = [];
  let last = 0;
  for (const m of text.matchAll(re)) {
    const i = m.index ?? 0;
    // Prefix match: only at the start of a word.
    if (i > 0 && !CJK.test(m[0]) && /[\p{L}\p{N}]/u.test(text[i - 1]!)) continue;
    if (i > last) out.push({ text: text.slice(last, i), hit: false });
    out.push({ text: m[0], hit: true });
    last = i + m[0].length;
  }
  if (last < text.length) out.push({ text: text.slice(last), hit: false });
  return out;
}
