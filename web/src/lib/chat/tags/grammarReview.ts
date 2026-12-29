// SPDX-License-Identifier: AGPL-3.0-or-later

import GrammarReview from '../../../components/chat/GrammarReview.svelte';
import { t } from '../../i18n/index.svelte';
import { heldFix } from '../grammar.svelte';
import type { MessageTag, RowContext } from '../row';

const shown = ({ m, chat, editing, streaming }: RowContext) => !editing && !streaming && !!heldFix(chat, m);

export default {
  id: 'grammarReview',
  order: 73,
  shown,
  text: () => t('chat.grammar.review.open'),
  title: () => t('chat.grammar.review.hint'),
  panel: { component: GrammarReview, shown },
} satisfies MessageTag;
