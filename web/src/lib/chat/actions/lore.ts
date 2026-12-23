// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'lore',
  order: 30,
  label: (row) => (row.isOpen('lore') ? t('chat.message.loreHide') : t('chat.message.loreShow')),
  icon: () => 'lore',
  pressed: (row) => row.isOpen('lore'),
  // Only replies from a character have lore to show.
  shown: ({ m }) => m.author_kind === 'character',
  run: (row) => row.toggle('lore'),
} satisfies MessageAction;
