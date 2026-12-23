// SPDX-License-Identifier: AGPL-3.0-or-later

import BranchNav from '../../../components/chat/BranchNav.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'branches',
  order: 80,
  shown: ({ m }) => m.siblings > 1,
  component: BranchNav,
} satisfies MessageTag;
