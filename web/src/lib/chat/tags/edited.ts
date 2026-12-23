// SPDX-License-Identifier: AGPL-3.0-or-later

import VersionsPanel from '../../../components/chat/VersionsPanel.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'edited',
  order: 70,
  shown: ({ m }) => !!m.version_count,
  text: () => t('chat.message.edited'),
  title: () => t('chat.message.editedHint'),
  panel: { component: VersionsPanel, shown: (row) => !!row.m.version_count && !row.editing },
} satisfies MessageTag;
