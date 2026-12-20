// SPDX-License-Identifier: AGPL-3.0-or-later
// File sizes for display. Lives outside lib/i18n so the catalog test sees its keys used.

import { fmt, t } from '../i18n/index.svelte';

/** A size in the largest unit that keeps the number at or above 1, counting 1024 to the next. */
export function bytes(n: number): string {
  const num = (x: number, digits: number) => fmt.number(x, { minimumFractionDigits: digits, maximumFractionDigits: digits });
  if (n < 1024) return t('common.size.b', { n: num(n, 0) });
  if (n < 1024 ** 2) return t('common.size.kb', { n: num(Math.round(n / 1024), 0) });
  if (n < 1024 ** 3) return t('common.size.mb', { n: num(n / 1024 ** 2, 1) });
  return t('common.size.gb', { n: num(n / 1024 ** 3, 2) });
}
