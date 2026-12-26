<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Every text a memory had, newest first (MEM-01). Restoring one makes a
     new version, so nothing is lost by it. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { Memory, MemoryVersion, RestoreMemory } from '../../lib/api/types';
  import { fmt, t } from '../../lib/i18n/index.svelte';
  import { attempt } from '../../lib/memory/ops';

  let { memory, locked }: { memory: Memory; locked: boolean } = $props();

  let list = $state<MemoryVersion[] | null>(null);
  let error = $state('');
  let busy = $state(false);

  $effect(() => {
    const id = memory.id;
    void memory.rev;
    let old = false;
    http
      .get<MemoryVersion[]>(`/api/memory/entries/${id}/versions`)
      .then((l) => {
        if (old) return;
        list = l;
        error = '';
      })
      .catch((e) => {
        if (!old) error = errText(e);
      });
    return () => {
      old = true;
    };
  });

  async function restore(v: MemoryVersion) {
    busy = true;
    const body: RestoreMemory = { op_id: newOpId(), base_rev: memory.rev, rev: v.rev };
    if (await attempt(() => http.post(`/api/memory/entries/${memory.id}/restore`, body))) app.toast(t('memory.versions.restored'), 'info');
    busy = false;
  }
</script>

{#if error}
  <p class="error">{error}</p>
{:else if !list}
  <p class="muted">{t('common.state.loading')}</p>
{:else}
  {#if locked}<p class="muted">{t('memory.versions.unsaved')}</p>{/if}
  <ol>
    <!-- The newest version is the text there is now. -->
    {#each list as v, i (v.rev)}
      <li>
        <div class="head">
          <span class="muted">{t('memory.versions.label', { rev: v.rev })} · {fmt.dateTime(v.created_at * 1000)}</span>
          {#if i === 0}
            <span class="muted">{t('memory.versions.current')}</span>
          {:else}
            <button disabled={busy || locked} aria-label={t('memory.versions.restoreNamed', { rev: v.rev })} onclick={() => restore(v)}>{t('memory.versions.restore')}</button>
          {/if}
        </div>
        {#if v.title}<b>{v.title}</b>{/if}
        <p>{v.content}</p>
      </li>
    {/each}
  </ol>
{/if}

<style>
  ol { list-style: none; margin: 6px 0 0; padding: 0; display: grid; gap: 8px; max-height: 40vh; overflow-y: auto; font-size: var(--text-sm); }
  li { min-width: 0; }
  li + li { border-top: 1px solid var(--border); padding-top: 6px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  p { margin: 2px 0 0; white-space: pre-wrap; overflow-wrap: anywhere; font-size: var(--text-sm); }
  .error { color: var(--danger); }
</style>
