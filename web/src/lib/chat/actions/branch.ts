// SPDX-License-Identifier: AGPL-3.0-or-later

import { app } from '../../app.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'branch',
  order: 50,
  label: () => t('chat.message.branch'),
  icon: () => 'branch',
  // The newest message is already where the next one goes, so there is
  // nothing to branch from.
  shown: (row) => !row.isLast,
  run: async ({ m, chat }) => {
    await chat.branchFrom(m);
    app.toast(t('chat.message.branched'));
  },
} satisfies MessageAction;
