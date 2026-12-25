<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Every memory book the user has (MEM-01), and what holds for all chats. A
     book's memories load when it is opened. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import KeepNewest from '../memory/KeepNewest.svelte';
  import MemoryBookBox from '../memory/MemoryBookBox.svelte';
  import SceneSettings from '../memory/SceneSettings.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import { keepNewest } from '../../lib/chat/summary.svelte';
  import type { ChatSummary, FullMemoryBook, MemoryBook } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { library } from '../../lib/library/library.svelte';
  import { onMemoryChange } from '../../lib/memory/ops';

  let books = $state.raw<MemoryBook[] | null>(null);
  let opened = $state.raw<Record<number, FullMemoryBook>>({});
  /** Group chats, by group: the chat list the app keeps has no group ids. */
  let groups = $state.raw(new Map<number, string>());
  let error = $state('');

  const names = $derived((books ?? []).map((b) => ({ id: b.id, name: b.name })));

  let asked = 0;
  let newest: Promise<void> = Promise.resolve();
  /** Resolves once the list shows everything stored before the call. */
  function load(): Promise<void> {
    return (newest = fetchBooks());
  }
  async function fetchBooks(): Promise<void> {
    const mine = ++asked;
    try {
      const list = await http.get<MemoryBook[]>('/api/memory/books');
      const ids = list.filter((b) => opened[b.id]).map((b) => b.id);
      const full = await Promise.all(ids.map((id) => http.get<FullMemoryBook>(`/api/memory/books/${id}`)));
      if (mine !== asked) return newest;
      books = list;
      // One opened meanwhile stays.
      opened = { ...opened, ...Object.fromEntries(full.map((f) => [f.book.id, f])) };
      error = '';
      if (groups.size === 0 && list.some((b) => b.scope.startsWith('group:'))) {
        const chats = await http.get<ChatSummary[]>('/api/chats');
        groups = new Map(chats.flatMap((c) => (c.group_id === null ? [] : [[c.group_id, c.title]])));
      }
    } catch (e) {
      if (mine === asked) error = errText(e);
    }
  }

  async function toggle(id: number) {
    if (opened[id]) {
      const { [id]: _, ...rest } = opened;
      opened = rest;
      return;
    }
    try {
      const full = await http.get<FullMemoryBook>(`/api/memory/books/${id}`);
      opened = { ...opened, [id]: full };
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function placeName(scope: string): string {
    const [kind, raw] = scope.split(':');
    const id = Number(raw);
    if (kind === 'chat') return t('memory.place.chatNamed', { name: app.chatTitle(id) });
    if (kind === 'character') {
      const name = library.byId(id)?.name;
      return name ? t('memory.place.character', { name }) : t('memory.place.otherCharacter');
    }
    const title = groups.get(id);
    return title ? t('memory.place.groupNamed', { name: title }) : t('memory.place.otherGroup');
  }

  /** A fact can be added here where it is clear whom it is about. */
  function people(scope: string): { id: number; name: string }[] {
    const c = scope.startsWith('character:') ? library.byId(Number(scope.slice('character:'.length))) : undefined;
    return c ? [{ id: c.id, name: c.name }] : [];
  }

  onMount(() => {
    void load();
    // For the names of the characters books belong to.
    void library.ensure().catch(() => undefined);
    return onMemoryChange(() => void load());
  });
</script>

<div class="memory">
  <h1>{t('settings.index.page.memory')}</h1>
  <p class="muted">{t('memory.page.about')}</p>
  <label class="opt" data-setting="memory_hide">
    <input type="checkbox" checked={app.userSettings['memory_hide']?.value !== false} onchange={(e) => app.setUserSetting('memory_hide', e.currentTarget.checked)} />
    {t('memory.page.hide')}
  </label>
  <p class="muted">{t('memory.page.hideHint')}</p>
  <label class="opt" data-setting="history_keep_newest">
    {t('memory.page.keepNewest')}
    <KeepNewest value={keepNewest(app.userSettings['history_keep_newest']?.value)} label={t('memory.page.keepNewest')} onsave={(v) => app.setUserSetting('history_keep_newest', v)} />
  </label>
  <p class="muted">{t('memory.page.keepNewestHint')}</p>
  <SceneSettings />
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if !books}
    {#if !error}<p class="muted">{t('common.state.loading')}</p>{/if}
  {:else if books.length === 0}
    <p>{t('memory.page.empty')}</p>
  {:else}
    <ul>
      {#each books as b (b.id)}
        <li>
          <button class="book" aria-expanded={!!opened[b.id]} onclick={() => void toggle(b.id)}>
            <b>{b.name}</b>
            <span class="muted">{placeName(b.scope)} · {t('memory.book.count', { count: b.memories })}</span>
          </button>
          {#if opened[b.id]}<MemoryBookBox full={opened[b.id]!} books={names} people={people(b.scope)} places={[{ value: b.scope, label: placeName(b.scope) }]} onreload={load} />{/if}
        </li>
      {/each}
    </ul>
  {/if}
  <p class="muted">{t('memory.page.credit')}</p>
</div>

<style>
  .memory { padding: 16px; max-width: 760px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  p { margin: 0; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
  .error { color: var(--danger); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  li { display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  .book { display: flex; flex-wrap: wrap; gap: 2px 10px; align-items: baseline; text-align: left; overflow-wrap: anywhere; }
</style>
