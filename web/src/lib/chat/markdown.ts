// SPDX-License-Identifier: AGPL-3.0-or-later
// Message rendering (CHAT-07, CHAT-19).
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

const QUOTE = /"[^"\n]+"|\u201c[^\u201d\n]+\u201d/g;

/** Wraps quoted speech in text tokens so dialogue can be colored. */
function quotes(state: StateCore): void {
  for (const block of state.tokens) {
    if (block.type !== 'inline' || !block.children) continue;
    const out: Token[] = [];
    for (const t of block.children) {
      if (t.type !== 'text' || !QUOTE.test(t.content)) {
        out.push(t);
        continue;
      }
      QUOTE.lastIndex = 0;
      let last = 0;
      for (const m of t.content.matchAll(QUOTE)) {
        const at = m.index ?? 0;
        if (at > last) out.push(text(state, t.content.slice(last, at)));
        const open = new state.Token('html_inline', '', 0);
        open.content = '<q class="dq">';
        out.push(open, text(state, m[0]));
        const close = new state.Token('html_inline', '', 0);
        close.content = '</q>';
        out.push(close);
        last = at + m[0].length;
      }
      if (last < t.content.length) out.push(text(state, t.content.slice(last)));
    }
    block.children = out;
  }
}

function text(state: StateCore, content: string): Token {
  const t = new state.Token('text', '', 0);
  t.content = content;
  return t;
}

md.core.ruler.push('dialogue_quotes', quotes);

export function renderBlock(src: string): string {
  return md.render(src);
}

export function renderInline(src: string): string {
  return md.renderInline(src);
}

const FENCE = /^ {0,3}(`{3,}|~{3,})/;

/**
 * Splits markdown into blocks at blank lines, never inside a fenced code
 * block. Joining the blocks with "\n\n" gives back the same rendering.
 * A block keeps its exact text, so an unchanged block compares equal and
 * is not redrawn.
 */
export function splitBlocks(src: string): string[] {
  const lines = src.replace(/\r\n?/g, '\n').split('\n');
  const blocks: string[] = [];
  let cur: string[] = [];
  let fence: string | null = null;
  const flush = () => {
    if (cur.length) blocks.push(cur.join('\n'));
    cur = [];
  };
  for (const line of lines) {
    const f = FENCE.exec(line);
    if (fence) {
      cur.push(line);
      if (f && f[1]!.startsWith(fence[0]!) && f[1]!.length >= fence.length && line.trim() === f[1]) fence = null;
      continue;
    }
    if (f) {
      fence = f[1]!;
      cur.push(line);
      continue;
    }
    if (line.trim() === '') {
      // A list or quote can continue after a blank line; keep it together
      // when the next line still belongs to it. Checked lazily on push.
      flush();
      continue;
    }
    if (cur.length === 0 && blocks.length > 0 && continues(blocks[blocks.length - 1]!, line)) {
      cur = [blocks.pop()!, ''];
    }
    cur.push(line);
  }
  flush();
  return blocks;
}

const LIST_ITEM = /^\s*([-*+]|\d+[.)])\s/;

/** A loose list (items separated by blank lines) stays one block. */
function continues(prev: string, line: string): boolean {
  const lastLine = prev.slice(prev.lastIndexOf('\n') + 1);
  return LIST_ITEM.test(prev) && (LIST_ITEM.test(line) || (/^\s{2,}\S/.test(line) && LIST_ITEM.test(lastLine)));
}

// ---- live preview in the composer ------------------------------------------

function esc(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

const LIVE = /(\*\*[^*\n]+\*\*|\*[^*\n]+\*|_[^_\n]+_|`[^`\n]+`|"[^"\n]+"|\u201c[^\u201d\n]+\u201d)/g;

/**
 * Colors markdown in the text being typed (CHAT-07 live preview). The
 * result is laid over the textarea, so it may only change colors: any
 * change of font, weight or slant would move the caret off its glyph.
 * Every character of the input appears exactly once in the output.
 */
export function highlightLive(src: string): string {
  let out = '';
  let last = 0;
  for (const m of src.matchAll(LIVE)) {
    const at = m.index ?? 0;
    out += esc(src.slice(last, at));
    const tok = m[0];
    if (tok.startsWith('**')) out += span('lm-strong', tok, 2);
    else if (tok.startsWith('*') || tok.startsWith('_')) out += span('lm-em', tok, 1);
    else if (tok.startsWith('`')) out += span('lm-code', tok, 1);
    else out += `<span class="lm-q">${esc(tok)}</span>`;
    last = at + tok.length;
  }
  out += esc(src.slice(last));
  // A trailing newline needs content after it or the overlay is one line short.
  return out + (src.endsWith('\n') ? ' ' : '');
}

function span(cls: string, tok: string, n: number): string {
  const mark = `<span class="lm-mark">${esc(tok.slice(0, n))}</span>`;
  const end = `<span class="lm-mark">${esc(tok.slice(-n))}</span>`;
  return `<span class="${cls}">${mark}${esc(tok.slice(n, -n))}${end}</span>`;
}
