// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'heardBy',
  order: 42,
  label: () => t('chat.heardBy.change'),
  icon: () => 'characters',
  pressed: (row) => row.isOpen('heardBy'),
  shown: ({ chat }) => chat.kind === 'group',
  run: (row) => row.toggle('heardBy'),
} satisfies MessageAction;
