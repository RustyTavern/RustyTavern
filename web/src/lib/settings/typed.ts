// SPDX-License-Identifier: AGPL-3.0-or-later

type Box = Pick<HTMLInputElement, 'value' | 'addEventListener' | 'removeEventListener'>;

/**
 * Saves what a text box holds, then puts the stored text in it: that may be
 * the one from before, which redraws nothing. Anything typed meanwhile stays,
 * also when it is the same text again (#1217), and so does text that `save`
 * says was not saved, by giving false.
 */
export async function saveBox(el: Box, save: () => Promise<boolean>, stored: () => string): Promise<void> {
  let typed = false;
  const hear = () => (typed = true);
  el.addEventListener('input', hear);
  try {
    if (!(await save())) return;
  } finally {
    el.removeEventListener('input', hear);
  }
  if (!typed) el.value = stored();
}
