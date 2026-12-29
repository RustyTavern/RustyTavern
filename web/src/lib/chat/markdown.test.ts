// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { highlightLive, renderBlock, splitBlocks } from './markdown';

/** The text a reader sees, as the browser reads the markup. */
const strip = (html: string) => new DOMParser().parseFromString(html, 'text/html').body.textContent;

describe('splitBlocks', () => {
  it('splits paragraphs at blank lines', () => {
    expect(splitBlocks('a\nb\n\nc\n\n\nd')).toEqual(['a\nb\n', 'c\n', 'd']);
  });

  it('keeps fenced code whole', () => {
    const src = 'x\n\n```js\nconst a = 1;\n\nconst b = 2;\n```\n\ny';
    expect(splitBlocks(src)).toEqual(['x\n', '```js\nconst a = 1;\n\nconst b = 2;\n```\n', 'y']);
  });

  it('keeps an unclosed fence (still streaming) as the last block', () => {
    expect(splitBlocks('x\n\n```\ncode\n\nmore')).toEqual(['x\n', '```\ncode\n\nmore']);
  });

  it('keeps a loose list together', () => {
    expect(splitBlocks('- a\n\n- b\n\npara')).toEqual(['- a\n\n- b\n\n', 'para']);
  });

  it('only the last block changes while text streams in', () => {
    const full = 'First paragraph.\n\nSecond one, growing';
    const before = splitBlocks(full.slice(0, -4));
    const after = splitBlocks(full);
    expect(after[0]).toBe(before[0]);
    expect(after).toHaveLength(before.length);
  });

  it('normalizes CRLF', () => {
    expect(splitBlocks('a\r\n\r\nb')).toEqual(['a\n', 'b']);
  });
});

describe('renderBlock', () => {
  it('escapes raw html', () => {
    const html = renderBlock('<img src=x onerror=alert(1)> hi');
    expect(html).not.toContain('<img');
    expect(html).toContain('&lt;img');
  });

  it('colors dialogue and keeps emphasis', () => {
    const html = renderBlock('*She smiles.* "Hello there," she says.');
    expect(html).toContain('<em>She smiles.</em>');
    expect(html).toContain('<q class="dq">&quot;Hello there,&quot;</q>');
  });

  it('opens links safely and asks before remote images', () => {
    const html = renderBlock('see https://example.com and ![x](https://t.example/p.png)');
    expect(html).toContain('rel="noopener noreferrer nofollow"');
    expect(html).not.toContain('<img');
  });
});

describe('highlightLive', () => {
  it('keeps every character exactly once', () => {
    for (const s of ['*a* **b** `c` "d" e < & >', 'no marks', '*unclosed', 'line\n']) {
      const out = strip(highlightLive(s));
      expect(out.replace(/ $/, s.endsWith('\n') ? '' : ' ').trimEnd()).toBe(s.trimEnd());
    }
  });

  it('marks emphasis and quotes', () => {
    const out = highlightLive('*hi* "yo"');
    expect(out).toContain('<em>');
    expect(out).toContain('<q class="dq">');
  });
});
