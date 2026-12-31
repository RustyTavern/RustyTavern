// SPDX-License-Identifier: AGPL-3.0-or-later

import HeardByPanel from '../../../components/chat/HeardByPanel.svelte';
import { t } from '../../i18n/index.svelte';
import { heardByText } from '../hearing';
import type { MessageTag } from '../row';

export default {
  id: 'heardBy',
  order: 25,
  shown: ({ m }) => !!m.heard_by?.length,
  text: ({ m, chat }) => heardByText(chat.members, m.heard_by ?? []),
  title: () => t('chat.heardBy.hint'),
  // Also opened from the menu, for a message everyone hears.
  panel: { component: HeardByPanel, shown: (row) => !row.editing && !row.streaming },
} satisfies MessageTag;
