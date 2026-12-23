<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The things to do with one message, from `lib/chat/actions/`. Icons only:
     each button's name is its tooltip and its label for screen readers. -->
<script lang="ts">
  import { messageActions, type RowContext } from '../../lib/chat/row';
  import { press } from '../../lib/ext/press';
  import { registry } from '../../lib/ext/registry.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import IconButton from '../ui/IconButton.svelte';

  let { row, onclose }: { row: RowContext; onclose: () => void } = $props();
</script>

<div class="actions" role="toolbar" aria-label={t('chat.message.actions')}>
  {#each messageActions as a (a.id)}
    {#if a.shown?.(row) ?? true}
      <IconButton
        icon={a.icon(row)}
        label={a.label(row)}
        danger={a.danger}
        pressed={a.pressed?.(row)}
        onclick={() => {
          onclose();
          void a.run(row);
        }}
      />
    {/if}
  {/each}
  {#each registry.actions as a (`${a.extension}/${a.id}`)}
    <IconButton
      icon={a.icon}
      label={a.label}
      hint={t('extensions.actionFrom', { label: a.label, name: a.by })}
      onclick={() => {
        onclose();
        void press(a, `action:${a.id}`, { chatId: row.m.chat_id, messageId: row.m.id });
      }}
    />
  {/each}
</div>

<style>
  .actions { display: flex; justify-content: flex-end; gap: 2px; margin: 2px 0 6px; flex-wrap: wrap; }
</style>
