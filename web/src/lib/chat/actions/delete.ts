// SPDX-License-Identifier: AGPL-3.0-or-later

import { app } from '../../app.svelte';
import { askConfirm } from '../../ui/dialog.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'delete',
  order: 90,
  label: (row) => (row.isLast ? t('chat.message.del') : t('chat.message.delFrom')),
  icon: () => 'trash',
  danger: true,
  run: async ({ m, chat, isLast }) => {
    if (!(await askConfirm(isLast ? t('chat.message.delConfirm') : t('chat.message.delFromConfirm')))) return;
    const ids = await chat.deleteFrom(m);
    if (ids.length) {
      app.toast(t('chat.message.deleted', { count: ids.length }), 'info', { label: t('common.action.undo'), run: () => void chat.restoreMessages(ids, ids[ids.length - 1] ?? null) });
    }
  },
} satisfies MessageAction;
