<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { tick } from 'svelte';
  import { closable } from '../../lib/ui/back.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { Message } from '../../lib/api/types';
  import { reasoningOf, textOf, type ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import LiveTextarea from './LiveTextarea.svelte';
  import LoreUsed from './LoreUsed.svelte';
  import MessageVersions from './MessageVersions.svelte';
  import MessageActions from './MessageActions.svelte';
  import MessageBody from './MessageBody.svelte';
  import MessageImages from './MessageImages.svelte';
  import { imagesOf } from '../../lib/chat/attachments';
  import Reasoning from './Reasoning.svelte';
  import Avatar from '../ui/Avatar.svelte';
  import { onSwipe } from '../../lib/ui/swipe';

  interface Props {
    m: Message;
    chat: ChatState;
    isLast: boolean;
    editing: boolean;
    onedit: (on: boolean) => void;
    onnewswipe: () => void;
    /** Picking messages to delete: the row shows a checkbox and a click toggles it. */
    selecting?: boolean;
    selected?: boolean;
    /** Toggle this message; `extend` (Shift) picks the run from the last one picked. */
    onselect?: (extend: boolean) => void;
    /** Start picking, with this message picked. */
    onstartselect?: () => void;
    /** The chat summary stands in for this message, so the model does not get it. */
    covered?: boolean;
  }
  let { m, chat, isLast, editing, onedit, onnewswipe, selecting = false, selected = false, onselect, onstartselect, covered = false }: Props = $props();

  const text = $derived(textOf(m));
  const reasoning = $derived(reasoningOf(m));
  const streaming = $derived(m.status === 'streaming' || m.status === 'queued');
  let draft = $state('');
  let saving = $state(false);
  let showActions = $state(false);
  let showLore = $state(false);
  let showVersions = $state(false);

  let draftLoaded = false;
  let editEl = $state<HTMLElement>();

  async function summarizeHere() {
    chat.summary.open = true;
    try {
      await chat.summary.summarize(m.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function startEdit() {
    draftLoaded = true;
    draft = (await loadDraft(`edit:${m.id}`)) || text;
    onedit(true);
    // Ready to type, with the cursor after the text.
    await tick();
    const t = editEl?.querySelector('textarea');
    t?.focus();
    t?.setSelectionRange(t.value.length, t.value.length);
  }

  // Editing can also start from the keyboard (Up in the empty message box).
  $effect(() => {
    if (editing && !draftLoaded) void startEdit();
    if (!editing) draftLoaded = false;
  });

  async function save() {
    saving = true;
    const ok = await chat.edit(m, draft);
    saving = false;
    if (ok) {
      clearDraft(`edit:${m.id}`);
      onedit(false);
    }
  }

  function onEditKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !saving) {
      e.preventDefault();
      void save();
    }
  }

  function cancel() {
    clearDraft(`edit:${m.id}`);
    onedit(false);
  }

  function swipe(dir: -1 | 1) {
    if (dir === -1 && m.active_swipe === 0) return;
    const next = m.active_swipe + dir;
    if (next >= m.swipe_count && dir === 1 && isLast && m.author_kind === 'character') onnewswipe();
    else void chat.selectSwipe(m, next);
  }

  async function copy() {
    await navigator.clipboard?.writeText(text).catch(() => undefined);
    showActions = false;
  }

  async function toggleHidden() {
    showActions = false;
    await chat.setHidden(m, !m.hidden);
  }

  async function branch() {
    showActions = false;
    await chat.branchFrom(m);
    app.toast(t('chat.message.branched'));
  }

  async function newChat() {
    showActions = false;
    try {
      app.open({ kind: 'chat', id: await chat.duplicate(m.id) });
      void app.loadChats();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function del() {
    showActions = false;
    if (await askConfirm(isLast ? t('chat.message.delConfirm') : t('chat.message.delFromConfirm'))) {
      const ids = await chat.deleteFrom(m);
      if (ids.length) {
        app.toast(t('chat.message.deleted', { count: ids.length }), 'info', { label: t('common.action.undo'), run: () => void chat.restoreMessages(ids, ids[ids.length - 1] ?? null) });
      }
    }
  }
</script>

<!-- A finger swipe on the last reply steps through its alternates, as Left and Right do in the message box.
     While picking, a click on the row toggles it; the keyboard uses the row's checkbox. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<article
  {@attach onSwipe(
    (dir) => swipe(dir),
    () => isLast && m.author_kind === 'character' && !streaming && !editing,
  )}
  class={['msg', { user: m.author_kind === 'user', sys: m.author_kind === 'system' || m.author_kind === 'narrator', hiddenmsg: m.hidden, summarized: covered, selecting, picked: selected }]}
  onclick={(e) => {
    // The click on "Select messages" that started picking bubbles here too; it must not untick this row.
    if ((e.target as Element).closest('button')) return;
    if (selecting && !streaming) onselect?.(e.shiftKey);
  }}
>
  {#if selecting}
    <!-- The row takes the click, so the checkbox only shows the state and gives the row a name for screen readers. -->
    <input
      type="checkbox"
      class="pick"
      aria-label={t('chat.select.pick', { name: m.author_name })}
      checked={selected}
      disabled={streaming}
      onclick={(e) => {
        e.stopPropagation();
        e.preventDefault();
        if (!streaming) onselect?.(e.shiftKey);
      }}
    />
  {/if}
  <Avatar id={m.author_kind === 'character' ? m.author_id : null} name={m.author_name} />
  <div class="main">
    <header>
      {#if m.author_kind === 'character' && m.author_id !== null}
        <button class="name link" title={t('common.avatar.openCard', { name: m.author_name })} onclick={() => app.open({ kind: 'character', id: m.author_id! })}>{m.author_name}</button>
      {:else}
        <span class="name">{m.author_name}</span>
      {/if}
      {#if covered}<span class="tag cov" title={t('summary.covered')}>{t('summary.title')}</span>{/if}
      {#if m.hidden}<span class="tag" title={t('chat.message.status.hiddenHint')}>{t('chat.message.status.hidden')}</span>{/if}
      {#if m.status === 'interrupted'}<span class="tag warn" title={t('chat.message.status.interruptedHint')}>{t('chat.message.status.interrupted')}</span>{/if}
      {#if m.status === 'error'}<span class="tag err">{t('chat.message.status.error')}</span>{/if}
      {#if m.status === 'queued'}<span class="tag">{t('chat.message.status.queued')}</span>{/if}
      {#if m.lore_count}
        <button class="tag lore" aria-expanded={showLore} title={t('chat.message.loreHint')} onclick={() => (showLore = !showLore)}>
          {t('chat.message.lore', { count: m.lore_count })}
        </button>
      {/if}
      {#if m.version_count}
        <button class="tag edited" aria-expanded={showVersions} title={t('chat.message.editedHint')} onclick={() => (showVersions = !showVersions)}>{t('chat.message.edited')}</button>
      {/if}
      {#if m.siblings > 1}
        <span class="nav" title={t('chat.branches.title')}>
          <button class="icon" aria-label={t('chat.message.branchPrevious')} disabled={m.sibling_index === 0} onclick={() => chat.switchBranch(m, -1)}>⟨</button>
          {t('chat.message.branchPosition', { index: m.sibling_index + 1, total: m.siblings })}
          <button class="icon" aria-label={t('chat.message.branchNext')} disabled={m.sibling_index + 1 >= m.siblings} onclick={() => chat.switchBranch(m, 1)}>⟩</button>
        </span>
      {/if}
      <span class="spacer"></span>
      {#if !editing && !streaming && !selecting}
        <button class="icon" aria-label={t('chat.message.actions')} title={t('chat.message.actions')} aria-expanded={showActions} onclick={() => (showActions = !showActions)}>⋯</button>
      {/if}
    </header>
    {#if showActions && !selecting}
      <div {@attach closable(() => (showActions = false))}>
        <MessageActions
          hasLore={m.author_kind === 'character'}
          loreShown={showLore}
          {isLast}
          onedit={() => ((showActions = false), startEdit())}
          oncopy={copy}
          onlore={() => ((showActions = false), (showLore = !showLore))}
          hidden={m.hidden}
          onhide={toggleHidden}
          onbranch={branch}
          oncopychat={newChat}
          ondelete={del}
          onselect={() => ((showActions = false), onstartselect?.())}
          onsummarize={() => ((showActions = false), summarizeHere())}
        />
      </div>
    {/if}
    {#if showLore}<LoreUsed {m} />{/if}
    {#if showVersions && m.version_count && !editing}<MessageVersions {m} {chat} />{/if}
    {#if reasoning}<Reasoning text={reasoning} streaming={streaming && !text} />{/if}
    {#if editing}
      <div class="edit" bind:this={editEl}>
        <ExpandBox label={t('chat.message.editLabel')} placement="beside"><LiveTextarea bind:value={draft} maxRows={16} label={t('chat.message.editLabel')} oninput={(v) => saveDraft(`edit:${m.id}`, v)} onkeydown={onEditKey} /></ExpandBox>
        <div class="edit-actions">
          <button onclick={cancel} disabled={saving}>{t('common.action.cancel')}</button>
          <button class="primary" onclick={save} disabled={saving}>{saving ? t('common.state.saving') : t('common.action.save')}</button>
        </div>
      </div>
    {:else if text || !streaming}
      <MessageBody {text} streaming={streaming && !!text} />
    {/if}
    <MessageImages hashes={imagesOf(m)} />
    {#if m.author_kind === 'character' && (m.swipe_count > 1 || isLast) && !streaming}
      <div class="swipes">
        <button class="icon" aria-label={t('terms.swipe.previous')} disabled={m.active_swipe === 0} onclick={() => swipe(-1)}>‹</button>
        <span class="muted">{m.active_swipe + 1}/{m.swipe_count}</span>
        <button class="icon" aria-label={m.active_swipe + 1 >= m.swipe_count ? t('terms.swipe.new') : t('terms.swipe.next')} disabled={!isLast && m.active_swipe + 1 >= m.swipe_count} onclick={() => swipe(1)}>›</button>
      </div>
    {/if}
  </div>
</article>

<style>
  .msg { display: flex; gap: 10px; padding: 10px 14px; font-family: var(--chat-font); font-size: var(--chat-font-size); border-bottom: 1px solid color-mix(in srgb, var(--border) 50%, transparent); }
  .msg.user { background: var(--user-bg); }
  .msg.sys { opacity: 0.85; font-style: italic; }
  .msg.hiddenmsg { opacity: 0.55; }
  .msg.summarized { opacity: 0.7; }
  /* While picking, a click anywhere on the row toggles it, so links and buttons inside step aside. */
  .msg.selecting { cursor: pointer; user-select: none; }
  .msg.selecting .main { pointer-events: none; }
  .msg.picked { background: color-mix(in srgb, var(--accent) 16%, transparent); }
  .pick { flex: none; width: 20px; height: 20px; margin: 8px 0 0; accent-color: var(--accent); cursor: pointer; }
  .name.link { background: none; border: 0; padding: 0; font: inherit; font-weight: 600; color: inherit; cursor: pointer; }
  .name.link:hover { text-decoration: underline; }
  .main { flex: 1; min-width: 0; }
  header { display: flex; align-items: center; gap: 6px; min-height: 26px; margin-bottom: 2px; flex-wrap: wrap; }
  .name { font-weight: 600; }
  .tag { font-size: var(--text-xs); padding: 0 6px; border-radius: var(--radius-sm); background: var(--panel-2); color: var(--muted); }
  .tag.warn { color: var(--quote); }
  .tag.err { color: var(--danger); }
  .tag.lore, .tag.edited { border: none; cursor: pointer; font-style: normal; line-height: inherit; padding: 0 6px; min-height: 0; }
  .tag.lore:hover, .tag.lore[aria-expanded='true'], .tag.edited:hover, .tag.edited[aria-expanded='true'] { color: var(--text); }
  .nav { font-size: var(--text-sm); color: var(--muted); display: inline-flex; align-items: center; }
  .spacer { flex: 1; }
  .swipes { display: flex; align-items: center; gap: 4px; justify-content: flex-end; font-size: var(--text-md); }
  .swipes button { font-size: var(--text-2xl); }
  .edit { display: grid; gap: 6px; }
  .edit-actions { display: flex; gap: 6px; justify-content: flex-end; }
</style>
