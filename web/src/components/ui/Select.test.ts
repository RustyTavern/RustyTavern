// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { beforeAll, describe, expect, it } from 'vitest';
import Select from './Select.svelte';

const options = [
  { value: 'a', label: 'Alpha' },
  { value: 'b', label: 'Beta' },
];

describe('Select', () => {
  beforeAll(() => {
    // jsdom has no layout, so no scrollIntoView.
    Element.prototype.scrollIntoView = () => {};
  });

  it('stays open when the page scrolls under it (#531)', async () => {
    render(Select, { options, value: 'a', onchange: () => {}, label: 'Pick' });
    await fireEvent.click(screen.getByRole('combobox', { name: 'Pick' }));
    expect(screen.getByRole('listbox')).toBeTruthy();
    await fireEvent.scroll(document.body);
    expect(screen.getByRole('listbox')).toBeTruthy();
  });

  it('closes on a press outside', async () => {
    render(Select, { options, value: 'a', onchange: () => {}, label: 'Pick' });
    await fireEvent.click(screen.getByRole('combobox', { name: 'Pick' }));
    await fireEvent.pointerDown(document.body);
    expect(screen.queryByRole('listbox')).toBeNull();
  });
});
