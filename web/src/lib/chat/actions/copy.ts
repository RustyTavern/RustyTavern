// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'copy',
  order: 20,
  label: () => t('chat.message.copyText'),
  icon: () => 'copy',
  run: ({ m, chat }) => navigator.clipboard?.writeText(chat.shownText(m)).catch(() => undefined),
} satisfies MessageAction;
