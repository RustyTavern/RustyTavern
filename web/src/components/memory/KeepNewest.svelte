<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How many of the newest messages stay in the prompt whatever covers them
     (`history_keep_newest`, #854). `value` is the number in use. -->
<script lang="ts">
  import { keepNewest } from '../../lib/chat/summary.svelte';

  let { value, label, onsave }: { value: number; label: string; onsave: (value: number | null) => Promise<unknown> } = $props();

  async function change(el: HTMLInputElement) {
    await onsave(el.value === '' ? null : keepNewest(Number(el.value)));
    // The number in use may be the one from before, which redraws nothing.
    el.value = String(value);
  }
</script>

<input type="number" min="1" max="10000" aria-label={label} {value} onchange={(e) => void change(e.currentTarget)} />

<style>
  input { max-width: 8em; }
</style>
