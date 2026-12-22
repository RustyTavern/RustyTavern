// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'queued',
  order: 50,
  shown: ({ m }) => m.status === 'queued',
  text: () => t('chat.message.status.queued'),
} satisfies MessageTag;
