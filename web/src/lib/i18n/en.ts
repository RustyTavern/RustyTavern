// SPDX-License-Identifier: AGPL-3.0-or-later
// The English catalog: the source every other locale is checked against.
// One file per screen area under en/ keeps parallel changes apart.

import type { Tree } from './types';
import { admin } from './en/admin';
import { chat } from './en/chat';
import { commands } from './en/commands';
import { common } from './en/common';
import { errors } from './en/errors';
import { library } from './en/library';
import { lorebooks } from './en/lorebooks';
import { search } from './en/search';
import { settings } from './en/settings';
import { shell } from './en/shell';
import { tags } from './en/tags';
import { terms } from './en/terms';

export const en = {
  common,
  errors,
  terms,
  shell,
  chat,
  commands,
  library,
  settings,
  tags,
  admin,
  search,
  lorebooks,
} as const satisfies Tree;
