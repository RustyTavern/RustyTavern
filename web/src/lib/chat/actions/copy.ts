// SPDX-License-Identifier: AGPL-3.0-or-later

import { textOf } from '../chat.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'copy',
  order: 20,
  label: () => t('chat.message.copyText'),
  icon: () => 'copy',
  run: ({ m }) => navigator.clipboard?.writeText(textOf(m)).catch(() => undefined),
} satisfies MessageAction;
