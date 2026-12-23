// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'hide',
  order: 40,
  label: ({ m }) => (m.hidden ? t('chat.message.unhide') : t('chat.message.hide')),
  icon: ({ m }) => (m.hidden ? 'show' : 'hide'),
  run: async ({ m, chat }) => {
    await chat.setHidden(m, !m.hidden);
  },
} satisfies MessageAction;
