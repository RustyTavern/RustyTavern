<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The lorebooks a character or a chat uses, where each comes from, and the
     attachments this screen can change (PRM-09). Every change sends one
     attachment with the revision it was based on; a conflict reloads the
     list and changes nothing. Other tabs' changes arrive as events. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { onMount, untrack } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId, qs } from '../../lib/api/http';
  import { t } from '../../lib/i18n/index.svelte';
  import {
    attachable,
    baseRev,
    characterRows,
    chatRows,
    parsePriority,
    type BookSummary,
    type ChatBook,
    type LinkView,
    type Row,
  } from '../../lib/library/lorebookLinks';

  let { kind, id, groupId = null }: { kind: 'character' | 'chat'; id: number; groupId?: number | null } = $props();

  const SOURCE = {
    global: 'lorebooks.source.global',
    character: 'lorebooks.source.character',
    group: 'lorebooks.source.group',
    chat: 'lorebooks.source.chat',
  } as const;
  const SOURCE_HINT = {
    global: 'lorebooks.sourceHint.global',
    character: 'lorebooks.sourceHint.character',
    group: 'lorebooks.sourceHint.group',
    chat: 'lorebooks.sourceHint.chat',
  } as const;

  const own = $derived(`${kind}:${id}`);
  let rows = $state<Row[]>([]);
  let links = $state<LinkView[]>([]);
  let books = $state<BookSummary[]>([]);
  let loaded = $state(false);
  let busy = $state(false);
  let pick = $state('');
  let target = $state('');

  const choices = $derived(attachable(books, rows));
  const targets = $derived(
    kind === 'chat' && groupId !== null
      ? [
          { scope: own, label: 'lorebooks.target.chat' as const },
          { scope: `group:${groupId}`, label: 'lorebooks.target.group' as const },
        ]
      : [],
  );

  const attachments = (scope: string) => http.get<LinkView[]>(`/api/lorebooks/attachments${qs({ scope })}`);

  // Loads can overlap when events arrive together; only the newest one lands.
  let loadSeq = 0;
  async function load() {
    const seq = ++loadSeq;
    try {
      const all = await http.get<BookSummary[]>('/api/lorebooks');
      let nextLinks: LinkView[];
      let nextRows: Row[];
      if (kind === 'chat') {
        const [inChat, chatLinks, groupLinks] = await Promise.all([
          http.get<ChatBook[]>(`/api/chats/${id}/lorebooks`),
          attachments(own),
          groupId !== null ? attachments(`group:${groupId}`) : Promise.resolve([] as LinkView[]),
        ]);
        nextLinks = [...chatLinks, ...groupLinks];
        nextRows = chatRows(inChat, nextLinks, id, groupId);
      } else {
        nextLinks = await attachments(own);
        const globals = app.userSettings['lorebooks']?.value;
        nextRows = characterRows(Array.isArray(globals) ? (globals as number[]) : [], all, nextLinks);
      }
      if (seq !== loadSeq) return;
      books = all;
      links = nextLinks;
      rows = nextRows;
      loaded = true;
    } catch (e) {
      if (seq === loadSeq) app.toast(errText(e), 'error');
    }
  }

  // Reloads when the editor moves to another character or chat.
  $effect(() => {
    void own;
    void groupId;
    untrack(() => void load());
  });

  onMount(() => {
    return app.onAnyEvent((e) => {
      if (e.kind === 'lorebook' || e.kind === 'lorebook_link') void load();
      else if (e.kind === 'setting' && (e.payload as { key?: string }).key === 'lorebooks') void load();
      // A character joining or leaving a chat brings its books in or out.
      else if (kind === 'chat' && e.kind === 'chat') {
        const p = e.payload as { chat_id: number; op: string };
        if (p.chat_id === id && p.op === 'members_changed') void load();
      }
    });
  });

  /** Sets one attachment. Returns whether it was saved. */
  async function send(book: number, scope: string, mode: 'on' | 'off' | 'none', priority: number | null = null): Promise<boolean> {
    busy = true;
    try {
      await http.post(`/api/lorebooks/${book}/attach`, {
        op_id: newOpId(),
        scope,
        base_rev: baseRev(links, book, scope),
        mode,
        ...(priority !== null ? { priority } : {}),
      });
      await load();
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        app.toast(t('lorebooks.conflict'), 'info');
        await load();
      } else {
        app.toast(errText(e), 'error');
      }
      return false;
    } finally {
      busy = false;
    }
  }

  async function setPriority(r: Row, input: HTMLInputElement) {
    if (!r.link) return;
    const p = parsePriority(input.value);
    if (p === undefined) {
      app.toast(t('lorebooks.priorityInvalid'), 'error');
      input.value = r.link.priority === null ? '' : String(r.link.priority);
      return;
    }
    if (p === r.link.priority) return;
    // On failure the field shows what is stored now, which may be newer than `r`.
    if (!(await send(r.id, r.link.scope, 'on', p))) {
      const now = rows.find((x) => x.id === r.id)?.link?.priority;
      input.value = now == null ? '' : String(now);
    }
  }

  function toggle(r: Row, on: boolean) {
    // Turning a book back on removes the chat's "off", so whatever brought
    // the book in applies again.
    void send(r.id, `chat:${id}`, on ? 'none' : 'off');
  }

  async function attach() {
    const book = Number(pick);
    if (!book) return;
    if (await send(book, target || own, 'on')) pick = '';
  }
</script>

<div class="links">
  <p class="muted small">{kind === 'chat' ? t('lorebooks.intro.chat') : t('lorebooks.intro.character')}</p>
  {#if !loaded}
    <p class="muted small">{t('lorebooks.loading')}</p>
  {:else if rows.length === 0}
    <p class="muted small" data-testid="lorebooks-empty">{t('lorebooks.empty')}</p>
  {:else}
    <ul>
      {#each rows as r (r.id)}
        <li class={{ off: !r.active }} data-book={r.id}>
          <span class="name">{r.name}</span>
          <span class="chip" title={t(SOURCE_HINT[r.source])}>{t(SOURCE[r.source])}</span>
          {#if r.link}
            <input
              class="prio"
              type="number"
              step="1"
              value={r.link.priority === null ? '' : String(r.link.priority)}
              placeholder={String(r.bookPriority)}
              title={t('lorebooks.priorityHint', { priority: r.bookPriority })}
              aria-label={t('lorebooks.priority', { name: r.name })}
              disabled={busy}
              onchange={(e) => setPriority(r, e.currentTarget)}
            />
            <button disabled={busy} onclick={() => r.link && send(r.id, r.link.scope, 'none')} aria-label={t('lorebooks.detachName', { name: r.name })}>{t('lorebooks.detach')}</button>
          {:else}
            <span class="prio muted" title={t('lorebooks.priorityHint', { priority: r.bookPriority })}>{r.priority}</span>
          {/if}
          {#if kind === 'chat' && r.canToggle}
            <label class="use">
              <input type="checkbox" checked={r.active} disabled={busy} onchange={(e) => toggle(r, e.currentTarget.checked)} aria-label={t('lorebooks.useName', { name: r.name })} />
              {r.active ? t('lorebooks.use') : t('lorebooks.off')}
            </label>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if loaded && choices.length > 0}
    <div class="attach">
      <Select
        class="grow"
        value={pick}
        label={t('lorebooks.attachBook')}
        options={[{ value: '', label: t('lorebooks.pick') }, ...choices.map((b) => ({ value: String(b.id), label: b.name }))]}
        onchange={(v) => (pick = v)}
      />
      {#if targets.length}
        <Select value={target} label={t('lorebooks.attachTo')} options={targets.map((o) => ({ value: o.scope, label: t(o.label) }))} onchange={(v) => (target = v)} />
      {/if}
      <button disabled={busy || !pick} onclick={attach}>{t('lorebooks.attach')}</button>
    </div>
  {/if}
</div>

<style>
  .links { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; min-width: 0; }
  .small { font-size: var(--text-sm); margin: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; padding: 4px 6px; border-radius: var(--radius-sm); background: var(--bg-2); font-size: var(--text-md); }
  li.off .name { color: var(--muted); text-decoration: line-through; }
  .name { flex: 1; min-width: 8em; max-width: 100%; overflow: hidden; text-overflow: ellipsis; overflow-wrap: anywhere; }
  .chip { font-size: var(--text-xs); padding: 1px 8px; border-radius: var(--radius-pill); border: 1px solid var(--border); }
  .prio { width: 5em; text-align: right; }
  .use { display: flex; align-items: center; gap: 4px; font-size: var(--text-sm); }
  .attach { display: flex; flex-wrap: wrap; gap: 6px; }
  .attach :global(.select.grow) { flex: 1; min-width: 0; max-width: 100%; }
</style>
