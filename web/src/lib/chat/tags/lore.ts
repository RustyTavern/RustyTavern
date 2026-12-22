// SPDX-License-Identifier: AGPL-3.0-or-later

import LorePanel from '../../../components/chat/LorePanel.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'lore',
  order: 60,
  shown: ({ m }) => !!m.lore_count,
  text: ({ m }) => t('chat.message.lore', { count: m.lore_count ?? 0 }),
  title: () => t('chat.message.loreHint'),
  panel: { component: LorePanel },
} satisfies MessageTag;
