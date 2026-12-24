// SPDX-License-Identifier: AGPL-3.0-or-later

import ExtensionParts from '../../../components/ext/ExtensionParts.svelte';
import type { MessagePart } from '../row';

export default { kind: 'extensions', order: 90, component: ExtensionParts } satisfies MessagePart;
