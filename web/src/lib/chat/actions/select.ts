// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'select',
  order: 70,
  label: () => t('chat.select.start'),
  icon: () => 'select',
  run: (row) => row.startSelect(),
} satisfies MessageAction;
