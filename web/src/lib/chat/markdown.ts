// SPDX-License-Identifier: AGPL-3.0-or-later
// Message formatting (CHAT-07, CHAT-19, #356).
//
// One parser decides how message text is styled, everywhere it is shown:
// the posted message, the reply while it streams, swipes, the edit box and
// the message box. `renderBlock` gives the posted look; `highlightLive`
// gives the same elements over the raw text in an input, with the markers
// kept visible. Both come from the same markdown-it parse and the same
// dialogue rule, and app.css styles both through the same selectors, so a
// word cannot be one color while typing and another once posted.
//
// Messages are split into blocks (paragraphs, lists, fenced code) and each
// block renders on its own. While a reply streams, only its last block
// changes, so only that block is parsed and redrawn again; everything above
// it stays as it was. Raw HTML in messages is shown as text, never run.

import MarkdownIt from 'markdown-it';
import type StateCore from 'markdown-it/lib/rules_core/state_core.mjs';
import type Token from 'markdown-it/lib/token.mjs';

const md = new MarkdownIt({ html: false, linkify: true, breaks: true, typographer: false });
// Remote images in a message would load from any server the text names,
// which tells that server you read it. Shown as links instead.
md.disable('image');

const defaultLink =
  md.renderer.rules.link_open ?? ((tokens, idx, options, _env, self) => self.renderToken(tokens, idx, options));
md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
  const t = tokens[idx]!;
  t.attrSet('target', '_blank');
  t.attrSet('rel', 'noopener noreferrer nofollow');
  return defaultLink(tokens, idx, options, env, self);
};

// ---- dialogue ---------------------------------------------------------------

const OPENERS: Record<string, string> = { '"': '"', '\u201c': '\u201d' };

interface QuoteMark {
  tok: number;
  at: number;
}

/**
 * Wraps quoted speech in `<q class="dq">` so dialogue can be colored.
 *
 * A quote may hold emphasis (`"Hello **there**"`), so it is paired across
 * the inline tokens rather than inside one text run. It only closes at the
 * nesting depth it opened at: `"a *b" c*` would cross the emphasis, and is
 * left uncolored rather than producing tags that do not nest. A line break
 * ends an open quote, as speech rarely spans lines and an unmatched quote
 * would otherwise color the rest of the message.
 */
function dialogue(state: StateCore): void {
  for (const block of state.tokens) {
    if (block.type !== 'inline' || !block.children) continue;
    const kids = block.children;
    const pairs: [QuoteMark, QuoteMark][] = [];
    let open: (QuoteMark & { close: string; depth: number }) | null = null;
    let depth = 0;
    kids.forEach((t, tok) => {
      if (t.type === 'softbreak' || t.type === 'hardbreak') open = null;
      if (t.nesting < 0) depth--;
      if (t.nesting > 0) depth++;
      // The element the quote opened in has closed: it cannot close here.
      if (open && depth < open.depth) open = null;
      if (t.type !== 'text') return;
      for (let at = 0; at < t.content.length; at++) {
        const ch = t.content[at]!;
        if (open && ch === open.close) {
          const empty = open.tok === tok && open.at === at - 1;
          if (open.depth === depth && !empty) {
            pairs.push([open, { tok, at }]);
            open = null;
            continue;
          }
          const prev = open;
          open = null;
          // `""` is two marks, not a quote; anything else at the wrong depth
          // may start the next quote.
          if (prev.tok === tok && prev.at === at - 1) continue;
        }
        if (!open && ch in OPENERS) open = { tok, at, close: OPENERS[ch]!, depth };
      }
    });
    if (pairs.length) block.children = wrapQuotes(state, kids, pairs);
  }
}

/** Splits text tokens at the paired marks and inserts dq_open / dq_close. */
function wrapQuotes(state: StateCore, kids: Token[], pairs: [QuoteMark, QuoteMark][]): Token[] {
  // Cuts per token, as [offset, 'open' | 'close'], in order.
  const cuts = new Map<number, [number, 'open' | 'close'][]>();
  const add = (m: QuoteMark, kind: 'open' | 'close') => {
    const list = cuts.get(m.tok) ?? [];
    list.push([kind === 'open' ? m.at : m.at + 1, kind]);
    cuts.set(m.tok, list);
  };
  for (const [a, b] of pairs) {
    add(a, 'open');
    add(b, 'close');
  }
  const out: Token[] = [];
  kids.forEach((t, i) => {
    const list = cuts.get(i);
    if (!list) {
      out.push(t);
      return;
    }
    list.sort((x, y) => x[0] - y[0] || (x[1] === 'close' ? -1 : 1));
    let last = 0;
    for (const [at, kind] of list) {
      if (at > last) out.push(text(state, t.content.slice(last, at)));
      const q = new state.Token(kind === 'open' ? 'dq_open' : 'dq_close', 'q', kind === 'open' ? 1 : -1);
      if (kind === 'open') q.attrSet('class', 'dq');
      out.push(q);
      last = at;
    }
    if (last < t.content.length) out.push(text(state, t.content.slice(last)));
  });
  return out;
}

function text(state: StateCore, content: string): Token {
  const t = new state.Token('text', '', 0);
  t.content = content;
  return t;
}

/** The inline tokens as parsed, before text_join merges escapes into text. */
interface Piece {
  type: string;
  tag: string;
  markup: string;
  content: string;
  info: string;
  attrs: [string, string][] | null;
}

/**
 * Keeps a copy of each inline token list before text_join folds escapes
 * and entities into plain text, so `highlightLive` can still find every
 * source character. Only done when asked, as posted messages never need it.
 */
function keepPieces(state: StateCore): void {
  if (!(state.env as Env).source) return;
  for (const block of state.tokens) {
    if (block.type !== 'inline' || !block.children) continue;
    block.meta = {
      pieces: block.children.map(
        (t): Piece => ({ type: t.type, tag: t.tag, markup: t.markup, content: t.content, info: t.info, attrs: t.attrs }),
      ),
    };
  }
}

interface Env {
  source?: boolean;
}

md.core.ruler.before('text_join', 'dialogue_quotes', dialogue);
md.core.ruler.after('dialogue_quotes', 'keep_pieces', keepPieces);

// ---- posted messages --------------------------------------------------------

/** Renders one block, or a whole message: the posted look. */
export function renderBlock(src: string): string {
  return md.render(src);
}

export function renderInline(src: string): string {
  return md.renderInline(src);
}

/**
 * Splits a message into its top-level blocks (paragraphs, lists, quotes,
 * fenced code), using markdown-it's own block parser so the split always
 * agrees with how the whole text parses: rendering the blocks one by one
 * gives the same HTML as rendering the whole text (tested at every prefix
 * of the formatting table, and fuzzed). The block pass is cheap next to
 * inline parsing and rendering, which only the changed block pays. A block
 * keeps its exact text, so an unchanged block compares equal and is not
 * redrawn.
 */
export function splitBlocks(src: string): string[] {
  const text = src.replace(/\r\n?/g, '\n');
  const lines = text.split('\n');
  const tokens: Token[] = [];
  md.block.parse(text, md, {}, tokens);
  const blocks: string[] = [];
  const top = tokens.filter((t) => t.level === 0 && t.nesting >= 0 && t.map);
  top.forEach((t, i) => {
    const from = t.map![0];
    let to = t.map![1];
    // The last block runs to the end of the text: an unclosed fence (a
    // reply still streaming) keeps its trailing blank lines as code.
    // Any other block ends with the newline that followed it, which
    // decides whether a blank line at its end is still part of its code.
    const last = i === top.length - 1;
    if (last) to = lines.length;
    blocks.push(lines.slice(from, to).join('\n') + (last ? '' : '\n'));
  });
  return blocks;
}

// ---- the same formatting over raw text (inputs) ----------------------------

function esc(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

const MK = (s: string) => (s ? `<span class="mk">${esc(s)}</span>` : '');

/**
 * Formats the text being typed, for the layer drawn over a textarea
 * (CHAT-07). Uses the same parse as a posted message and emits the same
 * elements (`em`, `strong`, `q.dq`, `code`, `a`, `s`), with the markers
 * themselves kept as `.mk` spans; CSS under `.md.src` keeps the font
 * unchanged so every glyph stays under the caret. Every character of the
 * input appears exactly once in the output, in order.
 *
 * Where the parse cannot be lined up with the source (rare constructs),
 * that stretch is shown plain rather than guessed.
 */
export function highlightLive(src: string): string {
  // Whatever happens below, the characters must come out unchanged.
  const tail = src.endsWith('\n') ? ' ' : '';
  if (src.includes('\r')) return esc(src) + tail;
  const tokens = md.parse(src, { source: true } satisfies Env);
  const lineStart = [0];
  for (let i = 0; i < src.length; i++) if (src[i] === '\n') lineStart.push(i + 1);
  const lineEnd = (l: number) => (l + 1 < lineStart.length ? lineStart[l + 1]! - 1 : src.length);

  let out = '';
  let at = 0; // next source character to emit
  let line = 0;
  /** Emits source up to `to` as markers (block syntax, indentation). */
  const gap = (to: number) => {
    if (to > at) out += MK(src.slice(at, to));
    at = Math.max(at, to);
  };

  for (const t of tokens) {
    if ((t.type === 'fence' || t.type === 'code_block') && t.map) {
      // Each code line is the end of its source line, after any list,
      // quote or fence indentation; the fences themselves are markers.
      const first = t.type === 'fence' ? t.map[0] + 1 : t.map[0];
      const body = t.content.split('\n');
      if (body[body.length - 1] === '') body.pop();
      body.forEach((c, i) => {
        const l = first + i;
        if (l >= lineStart.length || !c) return;
        const end = lineEnd(l);
        const s = src.slice(lineStart[l]!, end);
        if (!s.endsWith(c) || end - c.length < at) return;
        gap(end - c.length);
        out += `<code>${esc(c)}</code>`;
        at = end;
      });
      continue;
    }
    // Table cells carry no line of their own; their row's is the last seen.
    if (t.map) line = t.map[0];
    if (t.type !== 'inline') continue;
    const pieces = (t.meta as { pieces?: Piece[] } | null)?.pieces;
    const pos = place(src, t.content, line, lineStart, lineEnd, at);
    if (!pieces || !pos) continue; // shown as markers/plain by the next gap
    const res = inlineSource(src, t.content, pos, pieces);
    gap(pos[0] ?? at);
    out += res.html;
    at = Math.max(at, res.end);
  }
  gap(src.length);
  return out + tail;
}

/**
 * Where each character of an inline token's content sits in the source.
 * Block parsing strips list markers, `>` and indentation, line by line, so
 * each content line is found on its source line. Null when one is not.
 */
function place(
  src: string,
  content: string,
  firstLine: number,
  lineStart: number[],
  lineEnd: (l: number) => number,
  from: number,
): number[] | null {
  const pos: number[] = [];
  const lines = content.split('\n');
  for (let i = 0; i < lines.length; i++) {
    const l = firstLine + i;
    if (l >= lineStart.length) return null;
    const s = src.slice(lineStart[l]!, lineEnd(l));
    const minCol = Math.max(0, from - lineStart[l]!);
    const col = lines[i] === '' ? minCol : s.indexOf(lines[i]!, minCol);
    if (col < 0) return null;
    for (let c = 0; c < lines[i]!.length; c++) pos.push(lineStart[l]! + col + c);
    if (i < lines.length - 1) pos.push(lineEnd(l));
  }
  return pos;
}

/** Tags the walk opens, by token type prefix. */
function openTag(p: Piece): string {
  if (p.type === 'dq_open') return '<q class="dq">';
  if (p.type === 'link_open') return '<a>';
  return `<${p.tag}>`;
}

/**
 * Walks the parsed inline pieces against the content, emitting the
 * content's own characters (mapped back to the source by `pos`) wrapped
 * in the elements the posted message would use.
 */
function inlineSource(src: string, content: string, pos: number[], pieces: Piece[]): { html: string; end: number } {
  let html = '';
  let c = 0; // index into content
  let srcAt = pos[0] ?? 0;
  const stack: string[] = [];

  /** Emits content[c, to) as text (or markers), with source gaps as markers. */
  const take = (to: number, mark = false) => {
    while (c < to) {
      const p = pos[c]!;
      if (p > srcAt) html += MK(src.slice(srcAt, p));
      let run = c + 1;
      while (run < to && pos[run] === pos[run - 1]! + 1) run++;
      const s = src.slice(p, pos[run - 1]! + 1);
      html += mark ? MK(s) : esc(s);
      srcAt = pos[run - 1]! + 1;
      c = run;
    }
  };
  const skipSpace = () => {
    let to = c;
    while (to < content.length && /\s/.test(content[to]!)) to++;
    take(to);
  };
  const expect = (s: string): boolean => {
    if (content.startsWith(s, c)) return true;
    skipSpace();
    return content.startsWith(s, c);
  };

  let ok = true;
  for (const p of pieces) {
    if (!ok) break;
    switch (p.type) {
      case 'text':
        if (p.content === '') break;
        if (!(ok = expect(p.content))) break;
        take(c + p.content.length);
        break;
      case 'text_special':
        if (!(ok = expect(p.markup))) break;
        if (p.info === 'escape') {
          take(c + 1, true);
          take(c + p.markup.length - 1);
        } else take(c + p.markup.length);
        break;
      case 'softbreak':
      case 'hardbreak': {
        const nl = content.indexOf('\n', c);
        if (!(ok = nl >= 0)) break;
        take(nl, true);
        take(nl + 1);
        break;
      }
      case 'code_inline': {
        if (!(ok = expect(p.markup))) break;
        const close = closingRun(content, p.markup, c + p.markup.length);
        if (!(ok = close >= 0)) break;
        html += '<code>';
        take(c + p.markup.length, true);
        take(close);
        take(close + p.markup.length, true);
        html += '</code>';
        break;
      }
      case 'dq_open':
        html += openTag(p);
        stack.push('q');
        break;
      case 'dq_close':
        html += '</q>';
        stack.pop();
        break;
      case 'link_open': {
        const lead = p.markup === 'autolink' ? '<' : p.markup === 'linkify' ? '' : '[';
        if (!(ok = lead === '' || expect(lead))) break;
        html += openTag(p);
        stack.push('a');
        take(c + lead.length, true);
        break;
      }
      case 'link_close': {
        const end = p.markup === 'autolink' ? c + 1 : p.markup === 'linkify' ? c : linkTail(content, c);
        if (!(ok = end >= 0 && end <= content.length)) break;
        take(end, true);
        html += '</a>';
        stack.pop();
        break;
      }
      default:
        if (p.type.endsWith('_open') && p.markup) {
          if (!(ok = expect(p.markup))) break;
          html += openTag(p);
          stack.push(p.tag);
          take(c + p.markup.length, true);
        } else if (p.type.endsWith('_close') && p.markup) {
          if (!(ok = expect(p.markup))) break;
          take(c + p.markup.length, true);
          html += `</${stack.pop()}>`;
        } else ok = false;
    }
  }
  while (stack.length) html += `</${stack.pop()}>`;
  // Anything left over (trailing spaces, or a stretch that could not be
  // lined up) is shown plain.
  take(content.length);
  return { html, end: srcAt };
}

/** The index of the backtick run that closes an inline code span. */
function closingRun(s: string, run: string, from: number): number {
  for (let i = s.indexOf(run, from); i >= 0; i = s.indexOf(run, i + 1)) {
    if (s[i - 1] !== '`' && s[i + run.length] !== '`') return i;
    while (s[i] === '`') i++;
  }
  return -1;
}

/** End of `](url "title")`, `][ref]` or a bare `]`, starting at `]`. */
function linkTail(s: string, at: number): number {
  if (s[at] !== ']') return -1;
  const open = s[at + 1];
  if (open !== '(' && open !== '[') return at + 1;
  const close = open === '(' ? ')' : ']';
  let depth = 0;
  for (let i = at + 1; i < s.length; i++) {
    const ch = s[i];
    if (ch === '\\') {
      i++;
      continue;
    }
    if (ch === open) depth++;
    else if (ch === close && --depth === 0) return i + 1;
  }
  return -1;
}
