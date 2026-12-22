// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'edit',
  order: 10,
  label: () => t('chat.message.edit'),
  icon: () => 'edit',
  run: (row) => row.startEdit(),
} satisfies MessageAction;
