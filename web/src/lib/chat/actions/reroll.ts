// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'reroll',
  order: 35,
  label: () => t('terms.swipe.new'),
  icon: () => 'reroll',
  // The newest reply has the arrow under it for this.
  shown: ({ m, isLast }) => m.author_kind === 'character' && !isLast,
  run: (row) => row.newSwipe(),
} satisfies MessageAction;
