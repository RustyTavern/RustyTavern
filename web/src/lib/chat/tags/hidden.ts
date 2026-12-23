// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'hidden',
  order: 20,
  shown: ({ m }) => m.hidden,
  text: () => t('chat.message.status.hidden'),
  title: () => t('chat.message.status.hiddenHint'),
} satisfies MessageTag;
