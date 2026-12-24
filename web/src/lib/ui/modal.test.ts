// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { closesOnOutside, holdsTypedInput, outsideMode } from './modal.svelte';

const dlg = (html: string) => {
  const d = document.createElement('div');
  d.innerHTML = html;
  return d;
};

describe('click outside a modal', () => {
  it('reads the setting, defaulting to smart', () => {
    expect(outsideMode(undefined)).toBe('smart');
    expect(outsideMode('junk')).toBe('smart');
    expect(outsideMode('always')).toBe('always');
    expect(outsideMode('never')).toBe('never');
  });
  it('sees typing fields but not checkboxes or buttons', () => {
    expect(holdsTypedInput(dlg('<input type="text">'))).toBe(true);
    expect(holdsTypedInput(dlg('<textarea></textarea>'))).toBe(true);
    expect(holdsTypedInput(dlg('<input type="checkbox"><button>ok</button>'))).toBe(false);
    expect(holdsTypedInput(dlg('<input readonly>'))).toBe(false);
  });
  it('smart closes read-only dialogs only; always and never are absolute', () => {
    const ro = dlg('<p>Delete?</p><button>Cancel</button>');
    const typed = dlg('<input>');
    expect(closesOnOutside('smart', ro)).toBe(true);
    expect(closesOnOutside('smart', typed)).toBe(false);
    expect(closesOnOutside('always', typed)).toBe(true);
    expect(closesOnOutside('never', ro)).toBe(false);
  });
});

describe('modal focus', () => {
  it('moves focus into the dialog and gives it back to the opener on close', async () => {
    const { modal } = await import('./modal.svelte');
    const opener = document.createElement('button');
    document.body.append(opener);
    opener.focus();
    const overlay = document.createElement('div');
    overlay.innerHTML = '<div><button id="a">A</button><button id="b">B</button></div>';
    document.body.append(overlay);
    const release = modal(() => {})(overlay) as () => void;
    expect(document.activeElement?.id).toBe('a');
    overlay.querySelector<HTMLElement>('#b')!.focus();
    overlay.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
    expect(document.activeElement?.id).toBe('a');
    release();
    expect(document.activeElement).toBe(opener);
    overlay.remove();
    opener.remove();
  });
});
