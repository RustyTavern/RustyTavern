// SPDX-License-Identifier: AGPL-3.0-or-later

import { t } from '../../i18n/index.svelte';
import type { MessageTag } from '../row';

export default {
  id: 'summary',
  order: 10,
  shown: (row) => row.covered,
  text: () => t('summary.title'),
  title: () => t('summary.covered'),
} satisfies MessageTag;
