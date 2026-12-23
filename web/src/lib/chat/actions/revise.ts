// SPDX-License-Identifier: AGPL-3.0-or-later

import { textOf } from '../chat.svelte';
import { t } from '../../i18n/index.svelte';
import type { MessageAction } from '../row';

export default {
  id: 'revise',
  order: 15,
  label: () => t('chat.revise.open'),
  icon: () => 'revise',
  pressed: (row) => row.isOpen('revise'),
  shown: ({ m, isLast }) => isLast && m.author_kind === 'character' && textOf(m).trim() !== '',
  run: (row) => row.toggle('revise'),
} satisfies MessageAction;
