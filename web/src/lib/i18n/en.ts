// SPDX-License-Identifier: AGPL-3.0-or-later
// The English catalog: the source every other locale is checked against.
// One file per screen area under en/ keeps parallel changes apart.

import type { Tree } from './types';
import { admin } from './en/admin';
import { chat } from './en/chat';
import { collections } from './en/collections';
import { commands } from './en/commands';
import { common } from './en/common';
import { connect } from './en/connect';
import { copy } from './en/copy';
import { errors } from './en/errors';
import { extensions } from './en/extensions';
import { library } from './en/library';
import { lorebooks } from './en/lorebooks';
import { memory } from './en/memory';
import { search } from './en/search';
import { settings } from './en/settings';
import { shell } from './en/shell';
import { summary } from './en/summary';
import { tags } from './en/tags';
import { terms } from './en/terms';
import { trackers } from './en/trackers';

export const en = {
  common,
  errors,
  extensions,
  terms,
  shell,
  chat,
  commands,
  connect,
  copy,
  library,
  collections,
  settings,
  tags,
  admin,
  search,
  lorebooks,
  summary,
  memory,
  trackers,
} as const satisfies Tree;
