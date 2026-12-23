// SPDX-License-Identifier: AGPL-3.0-or-later

import SwipesPanel from '../../../components/chat/SwipesPanel.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'swipes',
  order: 90,
  // Opened from the counter under the reply and from the menu, so the
  // header needs no label of its own.
  shown: () => false,
  panel: { component: SwipesPanel, shown: (row) => !row.editing && !row.streaming },
} satisfies MessageTag;
