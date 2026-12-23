// SPDX-License-Identifier: AGPL-3.0-or-later

import RevisePanel from '../../../components/chat/RevisePanel.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'revise',
  order: 95,
  // Opened from the menu, so the header needs no label of its own.
  shown: () => false,
  panel: { component: RevisePanel, shown: (row) => row.isLast && !row.editing && !row.streaming },
} satisfies MessageTag;
