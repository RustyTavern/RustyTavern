<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Where a memory goes in the prompt, as for a World Info entry (#874):
     with the other memories in the prompt order (PRM-18), or in the chat. The
     depth and role only mean something in the chat at a depth. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Memory, MemoryPlace, MemoryRole } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { MAX_DEPTH, parseDepth } from '../../lib/memory/memory';

  interface Props {
    memory: Memory;
    disabled: boolean;
    onchange: (patch: { place?: MemoryPlace; depth?: number; role?: MemoryRole }) => void;
  }
  let { memory, disabled, onchange }: Props = $props();

  // Before and after the card, as a SillyTavern file has it, are one place here.
  const inChat = $derived(memory.place === 'depth');

  function setDepth(input: HTMLInputElement) {
    const depth = parseDepth(input.value);
    if (depth === null) app.toast(t('memory.placement.depthInvalid', { max: MAX_DEPTH }), 'error');
    else if (depth !== memory.depth) onchange({ depth });
    // A refused number gives way to the stored one.
    input.value = String(memory.depth);
  }
</script>

<div class="pick">
  <span>{t('memory.placement.label')}</span>
  <Select
    value={inChat ? 'depth' : 'order'}
    label={t('memory.placement.label')}
    {disabled}
    options={[
      { value: 'order', label: t('memory.placement.inOrder') },
      { value: 'depth', label: t('memory.placement.atDepth') },
    ]}
    onchange={(v) => (v === 'depth') !== inChat && onchange({ place: v === 'depth' ? 'depth' : 'after_card' })}
  />
</div>
{#if inChat}
  <label class="pick">
    <span>{t('memory.placement.depth')}</span>
    <input type="number" min="0" max={MAX_DEPTH} step="1" value={memory.depth} {disabled} onchange={(e) => setDepth(e.currentTarget)} />
  </label>
  <div class="pick">
    <span>{t('memory.placement.role')}</span>
    <Select
      value={memory.role}
      label={t('memory.placement.role')}
      {disabled}
      options={[
        { value: 'system', label: t('memory.placement.system') },
        { value: 'user', label: t('memory.placement.user') },
        { value: 'assistant', label: t('memory.placement.assistant') },
      ]}
      onchange={(v) => v !== memory.role && onchange({ role: v as MemoryRole })}
    />
  </div>
{/if}

<style>
  .pick { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; }
  input { width: 6em; }
</style>
