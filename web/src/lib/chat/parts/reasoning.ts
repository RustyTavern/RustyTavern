// SPDX-License-Identifier: AGPL-3.0-or-later

import ReasoningPart from '../../../components/chat/ReasoningPart.svelte';
import type { MessagePart } from '../row';

export default { kind: 'reasoning', order: 10, component: ReasoningPart } satisfies MessagePart;
