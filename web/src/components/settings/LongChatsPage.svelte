<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What keeps a long chat on track, for all chats: the newest messages, the
     summary, memories and trackers (#890). -->
<script lang="ts">
  import { onMount } from 'svelte';
  import LongChatRow from '../memory/LongChatRow.svelte';
  import SettingFold from '../ui/SettingFold.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Connection } from '../../lib/api/types';
  import { connectionList } from '../../lib/connections/list';
  import { t } from '../../lib/i18n/index.svelte';
  import { isChanged, longChats, rowShown, SECTIONS } from '../../lib/settings/longChats';

  const now = $derived(longChats({}, app.userSettings));
  const sections = $derived(
    SECTIONS.map((s) => {
      const keys = (s.more?.keys ?? []).filter((k) => rowShown(k, now));
      return { ...s, keys, changed: keys.filter((k) => isChanged(k, app.userSettings)).length };
    }),
  );
  let connections = $state.raw<Connection[]>([]);
  onMount(async () => {
    connections = await connectionList();
  });
</script>

<div class="long-chats">
  <h1>{t('settings.index.page.longChats')}</h1>
  <p class="muted">{t('settings.longChats.about')}</p>
  {#each sections as s (s.id)}
    <section aria-labelledby="long-chats-{s.id}">
      <h2 id="long-chats-{s.id}">{s.title()}</h2>
      {#each s.shown as key (key)}
        <LongChatRow setting={key} {now} {connections} />
      {/each}
      {#if s.more}
        <SettingFold id="long_chats.{s.id}" title={s.more.title()} count={s.keys.length} changed={s.changed}>
          {#each s.keys as key (key)}
            <LongChatRow setting={key} {now} {connections} />
          {/each}
        </SettingFold>
      {/if}
    </section>
  {/each}
</div>

<style>
  .long-chats { padding: 16px; max-width: 760px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0; padding: 12px 0 8px; font-size: var(--text-base); }
  p { margin: 0; }
  section { min-width: 0; padding: 0 16px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
  section :global(.setting), section :global(details) { border-top: 1px solid var(--border); }
</style>
