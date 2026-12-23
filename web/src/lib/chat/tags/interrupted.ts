// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'interrupted',
  order: 30,
  shown: ({ m }) => m.status === 'interrupted',
  text: () => t('chat.message.status.interrupted'),
  title: () => t('chat.message.status.interruptedHint'),
  tone: 'warn',
} satisfies MessageTag;
