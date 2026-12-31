<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Picks who hears a message of a group chat (#1155). An empty list is everybody. -->
<script lang="ts">
  import type { Member } from '../../lib/api/types';
  import { choices, toggled } from '../../lib/chat/hearing';
  import { t } from '../../lib/i18n/index.svelte';

  interface Props {
    members: Member[];
    /** Who writes the message, when a member does. */
    author?: number | null;
    value: number[];
    onchange: (value: number[]) => void;
  }
  let { members, author = null, value, onchange }: Props = $props();

  const options = $derived(choices(members, value, author));
</script>

<div class="heard" role="group" aria-label={t('chat.heardBy.label')}>
  <span class="muted">{t('chat.heardBy.label')}</span>
  <button class="chip" aria-pressed={value.length === 0} onclick={() => onchange([])}>{t('chat.heardBy.everyone')}</button>
  {#each options as m (m.character_id)}
    <button class="chip" aria-pressed={value.includes(m.character_id)} onclick={() => onchange(toggled(value, m.character_id, options))}>{m.name}</button>
  {/each}
</div>

<style>
  .heard { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; font-size: var(--text-md); }
  .chip { border-radius: var(--radius-lg); padding: 2px 10px; font-size: var(--text-md); }
  .chip[aria-pressed='true'] { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 22%, transparent); }
</style>
