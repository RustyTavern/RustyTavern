// SPDX-License-Identifier: AGPL-3.0-or-later

import ToolCallsPart from '../../../components/chat/ToolCallsPart.svelte';
import type { MessagePart } from '../row';

/** Draws the results too: each belongs to its call. */
export default { kind: 'tool_call', order: 15, component: ToolCallsPart } satisfies MessagePart;
