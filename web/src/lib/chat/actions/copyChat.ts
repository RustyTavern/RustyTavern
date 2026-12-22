// SPDX-License-Identifier: AGPL-3.0-or-later

import { app, errText } from '../../app.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'copyChat',
  order: 60,
  label: () => t('chat.message.copyChat'),
  icon: () => 'copyChat',
  run: async ({ m, chat }) => {
    try {
      app.open({ kind: 'chat', id: await chat.duplicate(m.id) });
      void app.loadChats();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  },
} satisfies MessageAction;
