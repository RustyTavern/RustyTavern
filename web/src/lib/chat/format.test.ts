// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
//
// One table of formatting cases, checked three ways at every prefix length
// (what a streaming reply shows after each token):
// 1. the streaming render (block by block) equals the whole-message render;
// 2. the message box overlay keeps every typed character exactly once;
// 3. the overlay puts each visible character in the same elements as the
//    posted message, so the shared CSS gives it the same color.
import { describe, expect, it } from 'vitest';
import { highlightLive, renderBlock, splitBlocks } from './markdown';

interface Case {
  name: string;
  src: string;
  /** The posted HTML, when the exact output matters. */
  html?: string;
}

const CASES: Case[] = [
  { name: 'plain text', src: 'Just words.', html: '<p>Just words.</p>\n' },
  { name: 'action', src: '*She smiles.*', html: '<p><em>She smiles.</em></p>\n' },
  { name: 'speech', src: '"Hello," she says.', html: '<p><q class="dq">&quot;Hello,&quot;</q> she says.</p>\n' },
  {
    name: 'bold inside an action',
    src: '*She **really** smiles.*',
    html: '<p><em>She <strong>really</strong> smiles.</em></p>\n',
  },
  {
    name: 'bold inside speech',
    src: '"Hello **there**," she says.',
    html: '<p><q class="dq">&quot;Hello <strong>there</strong>,&quot;</q> she says.</p>\n',
  },
  {
    name: 'italic inside speech',
    src: '"I *said* no."',
    html: '<p><q class="dq">&quot;I <em>said</em> no.&quot;</q></p>\n',
  },
  {
    name: 'speech inside an action',
    src: '*She whispers "run" and leaves.*',
    html: '<p><em>She whispers <q class="dq">&quot;run&quot;</q> and leaves.</em></p>\n',
  },
  {
    name: 'bold speech inside an action',
    src: '*She yells "**stop**" at him.*',
    html: '<p><em>She yells <q class="dq">&quot;<strong>stop</strong>&quot;</q> at him.</em></p>\n',
  },
  {
    name: 'mixed action, speech and bold',
    src: '*Nods.* "Fine, **fine**." *She __sighs__.* "Again?"',
    html:
      '<p><em>Nods.</em> <q class="dq">&quot;Fine, <strong>fine</strong>.&quot;</q> <em>She <strong>sighs</strong>.</em> ' +
      '<q class="dq">&quot;Again?&quot;</q></p>\n',
  },
  { name: 'bold italic', src: '***Very*** loud', html: '<p><em><strong>Very</strong></em> loud</p>\n' },
  { name: 'underscore emphasis', src: '_quietly_ said', html: '<p><em>quietly</em> said</p>\n' },
  { name: 'curly quotes', src: '\u201cHi \u201dthere\u201d', html: '<p><q class="dq">\u201cHi \u201d</q>there\u201d</p>\n' },
  { name: 'straight quote inside curly', src: '\u201cShe said "go"\u201d', html: '<p><q class="dq">\u201cShe said &quot;go&quot;\u201d</q></p>\n' },
  {
    name: 'quote crossing emphasis is left alone',
    src: '"a *b" c*',
    html: '<p>&quot;a <em>b&quot; c</em></p>\n',
  },
  { name: 'unmatched asterisk', src: '*She smiles', html: '<p>*She smiles</p>\n' },
  { name: 'unmatched bold', src: '**loud and', html: '<p>**loud and</p>\n' },
  { name: 'unmatched quote', src: '"Wait, she says', html: '<p>&quot;Wait, she says</p>\n' },
  { name: 'empty quotes', src: 'say "" then "this"', html: '<p>say &quot;&quot; then <q class="dq">&quot;this&quot;</q></p>\n' },
  { name: 'quote ends at a line break', src: '"one\ntwo" three', html: '<p>&quot;one<br>\ntwo&quot; three</p>\n' },
  { name: 'inline code keeps marks', src: 'run `*not* "this"` now', html: '<p>run <code>*not* &quot;this&quot;</code> now</p>\n' },
  { name: 'escaped asterisk', src: '\\*literal\\* stars', html: '<p>*literal* stars</p>\n' },
  { name: 'strikethrough', src: '~~gone~~ now', html: '<p><s>gone</s> now</p>\n' },
  { name: 'link', src: 'see [the map](https://example.com/m) now' },
  { name: 'bare link', src: 'see https://example.com now' },
  { name: 'raw html stays text', src: '<b>hi</b> *there*', html: '<p>&lt;b&gt;hi&lt;/b&gt; <em>there</em></p>\n' },
  { name: 'two paragraphs', src: '*Walks in.*\n\n"Hello **you**."' },
  { name: 'list with formatting', src: '- *one* thing\n- "two **things**"\n\n1. three' },
  { name: 'loose list', src: '- a *b*\n\n- "c"\n\nafter' },
  { name: 'blockquote', src: '> *quoted* "speech"\n> more' },
  { name: 'heading', src: '# A *big* "title"' },
  { name: 'fenced code', src: 'Before *this*.\n\n```js\nconst a = "*b*";\n\nlet c;\n```\n\nAfter "that".' },
  { name: 'unclosed fence (streaming)', src: 'Text\n\n```\ncode *x*' },
  { name: 'hard break', src: 'line one  \n*line two*' },
  { name: 'table', src: '| who | says |\n| --- | --- |\n| *Ann* | "hi **there**" |' },
  { name: 'nested list', src: '- outer *a*\n  - inner "b **c**"' },
  { name: 'star bullets', src: '* item *x*\n* "two"' },
  { name: 'italic inside bold', src: '**loud *and* clear**', html: '<p><strong>loud <em>and</em> clear</strong></p>\n' },
  { name: 'intraword underscores', src: 'snake_case_name stays', html: '<p>snake_case_name stays</p>\n' },
  { name: 'autolink', src: 'at <https://example.com> now' },
  { name: 'fence in a list', src: '- step\n  ```\n  *raw*\n  ```\n- next "one"' },
  { name: 'streaming partial', src: '*She leans in.* "I never **said** that," *she laughs.* "Not once."' },
];

/** The formatting elements around each visible character, as text. */
function chains(html: string, skipMarks: boolean): string[] {
  const root = document.createElement('div');
  root.innerHTML = html;
  const out: string[] = [];
  const walk = (n: Node) => {
    if (n.nodeType === 3) {
      const tags: string[] = [];
      for (let p = n.parentElement; p && p !== root; p = p.parentElement) {
        if (skipMarks && p.classList.contains('mk')) return;
        const t = p.tagName.toLowerCase();
        if (['em', 'strong', 'q', 'code', 'a', 's'].includes(t)) tags.unshift(t);
      }
      for (const ch of n.textContent ?? '') if (!/\s/.test(ch)) out.push(`${ch}:${tags.join('>')}`);
      return;
    }
    n.childNodes.forEach(walk);
  };
  walk(root);
  return out;
}

const strip = (html: string) => {
  const d = document.createElement('div');
  d.innerHTML = html;
  return d.textContent ?? '';
};

const streamed = (src: string) => splitBlocks(src).map((b) => renderBlock(b)).join('');

describe('message formatting table', () => {
  for (const c of CASES) {
    describe(c.name, () => {
      if (c.html !== undefined) {
        it('renders as posted', () => {
          expect(renderBlock(c.src)).toBe(c.html);
        });
      }

      it('streaming render equals the whole render at every prefix', () => {
        for (let n = 0; n <= c.src.length; n++) {
          const s = c.src.slice(0, n);
          expect(streamed(s), JSON.stringify(s)).toBe(renderBlock(s));
        }
      });

      it('overlay keeps every character at every prefix', () => {
        for (let n = 0; n <= c.src.length; n++) {
          const s = c.src.slice(0, n);
          const tail = s.endsWith('\n') ? ' ' : '';
          expect(strip(highlightLive(s)), JSON.stringify(s)).toBe(s + tail);
        }
      });

      it('overlay styles each character like the posted message at every prefix', () => {
        for (let n = 0; n <= c.src.length; n++) {
          const s = c.src.slice(0, n);
          expect(chains(highlightLive(s), true), JSON.stringify(s)).toEqual(chains(renderBlock(s), false));
        }
      });
    });
  }
});

describe('random text', () => {
  // A fixed seed, so a failure names a string that can be replayed.
  function rng(seed: number) {
    return () => {
      seed = (seed + 0x6d2b79f5) | 0;
      let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }
  const PARTS = ['*', '**', '_', '"', '\u201c', '\u201d', ' ', '\n', '\n\n', '- ', '1. ', '> ', '# ', 'a', 'bc', '`', '~~',
    '[x](u)', '\\*', '|', '```\n', '  \n', 'https://e.co '];
  it('keeps all three properties on 3000 random strings', () => {
    const r = rng(356);
    for (let i = 0; i < 3000; i++) {
      let s = '';
      const n = 1 + Math.floor(r() * 10);
      for (let j = 0; j < n; j++) s += PARTS[Math.floor(r() * PARTS.length)];
      const live = highlightLive(s);
      expect(strip(live), JSON.stringify(s)).toBe(s + (s.endsWith('\n') ? ' ' : ''));
      expect(chains(live, true), JSON.stringify(s)).toEqual(chains(renderBlock(s), false));
      expect(streamed(s), JSON.stringify(s)).toBe(renderBlock(s));
    }
  });
});

describe('overlay markers', () => {
  it('keeps markers visible and dimmed, inside their element', () => {
    expect(highlightLive('*a **b** c*')).toBe(
      '<em><span class="mk">*</span>a <strong><span class="mk">**</span>b<span class="mk">**</span></strong> c<span class="mk">*</span></em>',
    );
  });

  it('wraps speech that holds bold', () => {
    expect(highlightLive('"Hi **you**"')).toBe(
      '<q class="dq">"Hi <strong><span class="mk">**</span>you<span class="mk">**</span></strong>"</q>',
    );
  });

  it('dims block syntax', () => {
    expect(highlightLive('- *a*')).toBe('<span class="mk">- </span><em><span class="mk">*</span>a<span class="mk">*</span></em>');
  });

  it('escapes html', () => {
    expect(highlightLive('<i>&')).toBe('&lt;i&gt;&amp;');
  });

  it('pads a trailing newline so the overlay is as tall as the textarea', () => {
    expect(highlightLive('a\n').endsWith(' ')).toBe(true);
  });
});
