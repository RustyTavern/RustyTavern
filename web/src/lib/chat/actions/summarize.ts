// SPDX-License-Identifier: AGPL-3.0-or-later

import { app, errText } from '../../app.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'summarize',
  order: 80,
  label: () => t('summary.upToHere'),
  icon: () => 'summary',
  run: async ({ m, chat }) => {
    chat.summary.open = true;
    try {
      await chat.summary.summarize(m.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  },
} satisfies MessageAction;
