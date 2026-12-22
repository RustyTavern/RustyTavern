// SPDX-License-Identifier: AGPL-3.0-or-later

import TextPart from '../../../components/chat/TextPart.svelte';
import type { MessagePart } from '../row';

export default { kind: 'text', order: 20, component: TextPart } satisfies MessagePart;
