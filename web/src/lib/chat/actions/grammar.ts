// SPDX-License-Identifier: AGPL-3.0-or-later

import { app, errText } from '../../app.svelte';
import { t } from '../../i18n/index.svelte';
import { canFix } from '../grammar.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'grammar',
  order: 17,
  label: () => t('chat.grammar.open'),
  icon: () => 'grammar',
  shown: ({ m }) => canFix(m),
  run: async ({ m, chat }) => {
    try {
      await chat.fixGrammar([m]);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  },
} satisfies MessageAction;
