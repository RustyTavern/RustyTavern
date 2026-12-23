// SPDX-License-Identifier: AGPL-3.0-or-later

import OpenCallsPart from '../../../components/chat/OpenCallsPart.svelte';
import type { MessagePart } from '../row';

/** Below the text, which often leads up to the question. No stored part has
 *  this kind: these are the `tool_call` parts that still wait. */
export default { kind: 'open_call', order: 25, component: OpenCallsPart } satisfies MessagePart;
