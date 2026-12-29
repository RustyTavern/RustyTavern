// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
//
// DOM snapshots of the components that show message text (#356): the
// posted message, the same text while it streams, and the message box
// overlay. One formatter feeds all three, so the same words sit in the
// same elements in each.
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import LiveTextarea from './LiveTextarea.svelte';
import MessageBody from './MessageBody.svelte';

// jsdom has no layout; the box only uses this to re-measure its height.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

const TEXT = '*She **really** smiles.* "Hello **there**," she says. "I *said* no."\n\n- *one*\n- "two"';

let mounted: Record<string, unknown>[] = [];
afterEach(() => {
  for (const m of mounted) unmount(m);
  mounted = [];
  document.body.innerHTML = '';
});

function render<P extends Record<string, unknown>>(component: unknown, props: P): HTMLElement {
  const target = document.createElement('div');
  document.body.append(target);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  mounted.push(mount(component as any, { target, props }));
  flushSync();
  return target;
}

/** Markup without Svelte's scoping classes and anchors, so snapshots only change with the output. */
function clean(el: Element): string {
  const copy = el.cloneNode(true) as Element;
  const walker = document.createTreeWalker(copy, NodeFilter.SHOW_COMMENT);
  const anchors: Node[] = [];
  while (walker.nextNode()) anchors.push(walker.currentNode);
  for (const a of anchors) a.parentNode!.removeChild(a);
  return copy.innerHTML
    .replace(/\s*\bsvelte-[a-z0-9]+\b/g, '')
    .replace(/ class=""/g, '');
}

describe('message text DOM', () => {
  it('posted message', () => {
    expect(clean(render(MessageBody, { text: TEXT }))).toMatchSnapshot();
  });

  it('streaming reply shows the same markup plus the caret', () => {
    const live = clean(render(MessageBody, { text: TEXT, streaming: true }));
    expect(live).toMatchSnapshot();
    const done = clean(render(MessageBody, { text: TEXT }));
    expect(live.replace(' streaming', '').replace(/<span class="caret"[^>]*><\/span>/, '')).toBe(done);
  });

  it('message box overlay', () => {
    const el = render(LiveTextarea, { value: TEXT });
    const mirror = el.querySelector('.mirror')!;
    expect(mirror.className).toContain('md src');
    expect(clean(mirror)).toMatchSnapshot();
    expect(el.querySelector('textarea')!.value).toBe(TEXT);
  });

  it('overlay and posted message use the same elements for each word', () => {
    const posted = render(MessageBody, { text: TEXT });
    const box = render(LiveTextarea, { value: TEXT }).querySelector('.mirror')!;
    const words = (root: Element) =>
      [...root.querySelectorAll('em, strong, q')].map((e) => `${e.tagName}:${(e.textContent ?? '').replace(/[*_]/g, '')}`);
    expect(words(box)).toEqual(words(posted));
  });
});
