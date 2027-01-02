// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, test } from 'vitest';
import { saveBox } from './typed';

/** A text box, and typing in it the way a person does. */
function box(value: string) {
  const el = Object.assign(new EventTarget(), { value }) as unknown as HTMLInputElement;
  return { el, type: (text: string) => ((el.value = text), el.dispatchEvent(new Event('input'))) };
}

test('the stored text is shown after a save', async () => {
  const { el } = box('0.20');
  await saveBox(el, async () => true, () => '0.2');
  expect(el.value).toBe('0.2');
});

test('the same text typed again while it is saved stays', async () => {
  const { el, type } = box('0.2');
  await saveBox(
    el,
    async () => {
      el.value = '0.05'; // a change from elsewhere is shown
      type('0.2');
      return true;
    },
    () => '0.05',
  );
  expect(el.value).toBe('0.2');
});

test('text that could not be saved stays', async () => {
  const { el } = box('0.2');
  await saveBox(el, async () => false, () => '');
  expect(el.value).toBe('0.2');
});
