// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'swipes',
  order: 36,
  label: () => t('terms.swipe.overview'),
  icon: () => 'swipes',
  pressed: (row) => row.isOpen('swipes'),
  // A reply with one swipe may still have removed ones to bring back.
  shown: ({ m }) => m.author_kind === 'character' || m.swipe_count > 1,
  run: (row) => row.toggle('swipes'),
} satisfies MessageAction;
