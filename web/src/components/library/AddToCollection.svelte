<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Picks a collection, or makes one, and puts characters in it at once. -->
<script lang="ts">
  import type { Shelf } from '../../lib/api/types';
  import { createShelf } from '../../lib/chat/organize';
  import { t } from '../../lib/i18n/index.svelte';
  import { collect } from '../../lib/library/actions';
  import { library } from '../../lib/library/library.svelte';
  import Select from '../ui/Select.svelte';

  interface Props {
    ids: number[];
    /** Collections to leave out of the list. */
    except?: Shelf[];
    onadded?: (to: Shelf) => void;
  }
  let { ids, except = [], onadded }: Props = $props();

  let busy = $state(false);
  const options = $derived([
    { value: '', label: t('collections.addTo'), disabled: true },
    ...library.collections.filter((c) => !except.includes(c)).map((c) => ({ value: String(c.id), label: c.name })),
    { value: 'new', label: t('collections.newOption') },
  ]);

  async function add(v: string) {
    if (busy) return;
    busy = true;
    try {
      const to = v === 'new' ? await createShelf('characters') : library.collections.find((c) => String(c.id) === v);
      if (to && (await collect(ids, to, true))) onadded?.(to);
    } finally {
      busy = false;
    }
  }
</script>

<Select value="" label={t('collections.addTo')} disabled={busy || !ids.length} {options} onchange={(v) => void add(v)} />
