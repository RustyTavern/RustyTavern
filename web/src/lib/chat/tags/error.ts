// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'error',
  order: 40,
  shown: ({ m }) => m.status === 'error',
  text: () => t('chat.message.status.error'),
  tone: 'err',
} satisfies MessageTag;
