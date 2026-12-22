// SPDX-License-Identifier: AGPL-3.0-or-later

import ImagePart from '../../../components/chat/ImagePart.svelte';
import type { MessagePart } from '../row';

export default { kind: 'image', order: 30, component: ImagePart } satisfies MessagePart;
