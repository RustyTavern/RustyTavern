<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Clean up (CHAT-14, inspired by the owner's Chat Cleaner and the Duplicate
     Finder extension): review empty, tiny and copied chats and duplicate
     characters, then move the chosen ones to the trash in one step. A backup
     is taken first and everything can be restored. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId, qs } from '../../lib/api/http';
  import { library } from '../../lib/library/library.svelte';
  import { closable } from '../../lib/ui/back.svelte';

  interface ChatFinding {
    chat_id: number;
    rev: number;
    title: string;
    characters: string[];
    messages: number;
    user_messages: number;
    updated_at: number;
    reason: 'empty' | 'tiny' | 'duplicate';
    duplicate_of: number | null;
  }
  interface CharFinding {
    character_id: number;
    rev: number;
    name: string;
    creator: string | null;
    chats: number;
    reason: 'duplicate' | 'same_name' | 'empty';
    duplicate_of: number | null;
  }
  type Kind = 'chat' | 'character';
  interface Item {
    kind: Kind;
    id: number;
    base_rev: number;
  }
  interface Group {
    key: string;
    kind: Kind;
    title: string;
    hint: string;
    /** Chosen when the list loads: only groups that are safe to clear in bulk. */
    preset: boolean;
  }

  const GROUPS: Group[] = [
    { key: 'chat:empty', kind: 'chat', title: 'Empty chats', hint: 'Only greetings; you never wrote in them.', preset: true },
    { key: 'chat:duplicate', kind: 'chat', title: 'Copied chats', hint: 'Every message is also at the start of a longer or newer chat with the same characters, which is kept.', preset: true },
    { key: 'chat:tiny', kind: 'chat', title: 'Tiny chats', hint: 'A few messages at most. Check them before removing.', preset: false },
    { key: 'character:duplicate', kind: 'character', title: 'Duplicate characters', hint: 'Same card and image as another character, which is kept (the one with more chats).', preset: true },
    { key: 'character:same_name', kind: 'character', title: 'Same name, different card', hint: 'Possibly an older or edited copy. Compare before removing.', preset: false },
    { key: 'character:empty', kind: 'character', title: 'Nearly empty characters', hint: 'Almost no description, personality, scenario or first message.', preset: false },
  ];

  let { active = true }: { active?: boolean } = $props();

  let chats = $state<ChatFinding[] | null>(null);
  let characters = $state<CharFinding[]>([]);
  let tiny = $state(4);
  let undoToast = 0;
  let error = $state('');
  let picked = $state<Set<string>>(new Set());
  let confirming = $state(false);
  let busy = $state(false);
  let result = $state<{ trashed: Item[]; skipped: { kind: Kind; id: number; name: string; reason: string }[] } | null>(null);
  let undoing = $state(false);

  const k = (kind: Kind, id: number) => `${kind}:${id}`;

  async function load() {
    error = '';
    try {
      const r = await http.get<{ chats: ChatFinding[]; characters: CharFinding[] }>('/api/cleanup' + qs({ tiny }));
      chats = r.chats;
      characters = r.characters;
      void library.ensure().catch(() => undefined);
      picked = new Set([
        ...r.chats.filter((c) => GROUPS.find((g) => g.key === `chat:${c.reason}`)?.preset).map((c) => k('chat', c.chat_id)),
        ...r.characters.filter((c) => GROUPS.find((g) => g.key === `character:${c.reason}`)?.preset).map((c) => k('character', c.character_id)),
      ]);
    } catch (e) {
      error = errText(e);
    }
  }

  let loadedOnce = false;
  $effect(() => {
    if (active && !loadedOnce) {
      loadedOnce = true;
      void load();
    }
  });

  function rows(g: Group): { id: number; rev: number }[] {
    const reason = g.key.split(':')[1];
    return g.kind === 'chat'
      ? (chats ?? []).filter((c) => c.reason === reason).map((c) => ({ id: c.chat_id, rev: c.rev }))
      : characters.filter((c) => c.reason === reason).map((c) => ({ id: c.character_id, rev: c.rev }));
  }

  const groups = $derived(GROUPS.map((g) => ({ g, rows: rows(g) })).filter((x) => x.rows.length > 0));
  const chosen = $derived(groups.flatMap(({ g, rows }) => rows.filter((r) => picked.has(k(g.kind, r.id))).map((r) => ({ kind: g.kind, id: r.id, base_rev: r.rev }))));
  const chosenChats = $derived(chosen.filter((i) => i.kind === 'chat').length);
  const chosenChars = $derived(chosen.length - chosenChats);

  function setGroup(g: Group, on: boolean) {
    const next = new Set(picked);
    for (const r of rows(g)) {
      if (on) next.add(k(g.kind, r.id));
      else next.delete(k(g.kind, r.id));
    }
    picked = next;
  }

  function toggle(kind: Kind, id: number, on: boolean) {
    const next = new Set(picked);
    if (on) next.add(k(kind, id));
    else next.delete(k(kind, id));
    picked = next;
  }

  const chatTitle = (id: number | null) => (id === null ? '' : (chats?.find((c) => c.chat_id === id)?.title ?? app.chats.find((c) => c.id === id)?.title ?? `Chat ${id}`));
  const charName = (id: number | null) => (id === null ? '' : (library.byId(id)?.name ?? `Character ${id}`));
  const nameOf = (kind: Kind, id: number) =>
    kind === 'chat' ? chatTitle(id) || `Chat ${id}` : (characters.find((c) => c.character_id === id)?.name ?? charName(id));
  const count = (n: number, one: string, many: string) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
  const what = (nChats: number, nChars: number) =>
    [nChats ? count(nChats, 'chat', 'chats') : '', nChars ? count(nChars, 'character', 'characters') : ''].filter(Boolean).join(' and ');

  async function trash() {
    busy = true;
    const items = chosen;
    try {
      const r = await http.post<{ trashed: { kind: Kind; id: number; rev: number }[]; skipped: { kind: Kind; id: number; reason: string }[] }>(
        '/api/cleanup/trash',
        { op_id: newOpId(), items },
      );
      const done = {
        trashed: r.trashed.map((t) => ({ kind: t.kind, id: t.id, base_rev: t.rev })),
        skipped: r.skipped.map((s) => ({ ...s, name: nameOf(s.kind, s.id) })),
      };
      result = done;
      confirming = false;
      const nChats = r.trashed.filter((t) => t.kind === 'chat').length;
      if (r.trashed.length) {
        undoToast = app.toast(`Moved ${what(nChats, r.trashed.length - nChats)} to the trash.`, 'info', {
          label: 'Undo',
          run: () => {
            // A later batch replaces `result`; this toast undoes only its own.
            if (result === done) void undo();
          },
        });
      }
      void app.loadChats();
      await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  async function undo() {
    if (!result || undoing) return;
    undoing = true;
    if (undoToast) app.dismissToast(undoToast);
    const failed: string[] = [];
    for (const t of result.trashed) {
      try {
        await http.post('/api/trash/restore', { op_id: newOpId(), kind: t.kind, id: t.id });
      } catch (e) {
        failed.push(`${nameOf(t.kind, t.id)}: ${errText(e)}`);
      }
    }
    undoing = false;
    app.toast(failed.length ? `Restored all but ${failed.length}. See the trash for the rest.` : 'Restored everything from the trash.', failed.length ? 'error' : 'info');
    result = null;
    void app.loadChats();
    if (library.loaded) void library.load().catch(() => undefined);
    await load();
  }

  function when(secs: number): string {
    return new Date(secs * 1000).toLocaleDateString();
  }
</script>

<div class="cleanup">
  <h1>Clean up</h1>
  <p class="muted">
    Chats you opened and never used, short false starts, backup copies, and characters imported twice. Pick what to remove; it goes to the trash after a backup, and you can restore it
    for 30 days.
  </p>

  <div class="row small">
    <label class="opt">Tiny means at most <input type="number" min="0" max="50" bind:value={tiny} onchange={load} aria-label="Messages in a tiny chat" /> messages</label>
    <span class="grow"></span>
    <button onclick={load}>Look again</button>
  </div>

  {#if error}
    <p class="error">{error} <button onclick={load}>Try again</button></p>
  {:else if chats === null}
    <p class="muted">Looking through your chats and characters…</p>
  {/if}

  {#if result}
    <div class="result" role="status">
      <p>
        Moved {what(result.trashed.filter((t) => t.kind === 'chat').length, result.trashed.filter((t) => t.kind === 'character').length) || 'nothing'} to the trash.
        {#if result.trashed.length}<button disabled={undoing} onclick={undo}>{undoing ? 'Restoring…' : 'Undo'}</button>{/if}
        <button class="icon" aria-label="Dismiss" onclick={() => (result = null)}>×</button>
      </p>
      {#if result.skipped.length}
        <p class="small">These were left alone because they changed since the list was made or are gone. Look again to see them as they are now:</p>
        <ul class="small">
          {#each result.skipped as s (`${s.kind}:${s.id}`)}<li><strong>{s.name}</strong>: {s.reason}</li>{/each}
        </ul>
      {/if}
    </div>
  {/if}

  {#if chats !== null && groups.length === 0}
    <p class="muted">Nothing to clean up.</p>
  {/if}

  {#each groups as { g, rows } (g.key)}
    {@render groupView(g, rows.length)}
  {/each}

  {#if chosen.length}
    <div class="footer">
      {#if confirming}
        <div class="confirm" role="alertdialog" aria-label="Confirm moving to the trash" {@attach closable(() => (confirming = false))}>
          <p>Move {what(chosenChats, chosenChars)} to the trash? A backup is taken first, and you can restore them from the trash for 30 days.</p>
          <div class="row">
            <button class="danger" disabled={busy} onclick={trash}>{busy ? 'Moving…' : 'Move to the trash'}</button>
            <button disabled={busy} onclick={() => (confirming = false)}>Cancel</button>
          </div>
        </div>
      {:else}
        <button class="primary" onclick={() => (confirming = true)}>Move {what(chosenChats, chosenChars)} to the trash…</button>
      {/if}
    </div>
  {/if}
</div>

{#snippet groupView(g: Group, n: number)}
  <section>
    <div class="ghead">
      <h2>{g.title} <span class="muted">({n.toLocaleString()})</span></h2>
      <span class="grow"></span>
      <span class="pick">
        <button class="small" onclick={() => setGroup(g, true)}>Select all</button>
        <button class="small" onclick={() => setGroup(g, false)}>Select none</button>
      </span>
    </div>
    <p class="muted small">{g.hint}</p>
    <ul>
      {#if g.kind === 'chat'}
        {#each (chats ?? []).filter((c) => `chat:${c.reason}` === g.key) as c (c.chat_id)}
          <li>
            <input type="checkbox" checked={picked.has(k('chat', c.chat_id))} onchange={(e) => toggle('chat', c.chat_id, e.currentTarget.checked)} aria-label="Remove {c.title || `chat ${c.chat_id}`}" />
            <button class="link" onclick={() => app.open({ kind: 'chat', id: c.chat_id })}>{c.title || `Chat ${c.chat_id}`}</button>
            <span class="muted small">
              {c.characters.join(', ')} · {count(c.messages, 'message', 'messages')}{c.user_messages ? `, ${c.user_messages} yours` : ''} · {when(c.updated_at)}
              {#if c.duplicate_of !== null}· copy of <button class="link" onclick={() => app.open({ kind: 'chat', id: c.duplicate_of! })}>{chatTitle(c.duplicate_of)}</button>{/if}
            </span>
          </li>
        {/each}
      {:else}
        {#each characters.filter((c) => `character:${c.reason}` === g.key) as c (c.character_id)}
          <li>
            <input type="checkbox" checked={picked.has(k('character', c.character_id))} onchange={(e) => toggle('character', c.character_id, e.currentTarget.checked)} aria-label="Remove {c.name}" />
            <button class="link" onclick={() => app.open({ kind: 'character', id: c.character_id })}>{c.name}</button>
            <span class="muted small">
              {#if c.creator}by {c.creator} · {/if}{count(c.chats, 'chat', 'chats')}
              {#if c.duplicate_of !== null}· {c.reason === 'duplicate' ? 'same as' : 'also'} <button class="link" onclick={() => app.open({ kind: 'character', id: c.duplicate_of! })}>{charName(c.duplicate_of)}</button>{/if}
            </span>
          </li>
        {/each}
      {/if}
    </ul>
  </section>
{/snippet}

<style>
  .cleanup { padding: 16px; max-width: 820px; display: grid; gap: 12px; padding-bottom: calc(16px + var(--kb, 0px)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0; font-size: 15px; }
  p { margin: 0; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .grow { flex: 1; }
  .small { font-size: 12px; }
  .opt { display: flex; gap: 6px; align-items: center; }
  .opt input { width: 56px; }
  section { display: grid; gap: 4px; border-top: 1px solid var(--border); padding-top: 10px; }
  .ghead { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .pick { display: flex; gap: 6px; margin-left: auto; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
  li { display: flex; gap: 8px; align-items: baseline; flex-wrap: wrap; min-height: 28px; }
  .link { background: none; border: none; padding: 0; color: var(--text); text-decoration: underline; text-decoration-color: var(--border); cursor: pointer; font: inherit; }
  .muted .link { color: inherit; }
  .result { border: 1px solid var(--accent); border-radius: 8px; padding: 8px 10px; display: grid; gap: 6px; }
  .result ul { padding-left: 16px; list-style: disc; }
  .footer { position: sticky; bottom: 0; background: var(--bg); padding: 10px 0; border-top: 1px solid var(--border); }
  .confirm { display: grid; gap: 8px; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
