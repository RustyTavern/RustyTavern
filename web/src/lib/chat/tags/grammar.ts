// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import { beingFixed } from '../grammar.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'grammar',
  order: 72,
  shown: ({ m }) => beingFixed(m),
  text: () => t('chat.grammar.running'),
} satisfies MessageTag;
