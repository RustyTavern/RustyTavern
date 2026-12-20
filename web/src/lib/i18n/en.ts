// SPDX-License-Identifier: AGPL-3.0-or-later
// The English catalog: the source every other locale is checked against.
// One file per screen area under en/ keeps parallel changes apart.

import type { Tree } from './types';
import { common } from './en/common';

export const en = {
  common,
} as const satisfies Tree;
