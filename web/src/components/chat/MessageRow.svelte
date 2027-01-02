<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The frame of one message. What it shows comes from the lists in
     `lib/chat/row.ts`, so a feature adds a file there instead of editing
     this. -->
<script lang="ts">
  import { closable } from '../../lib/ui/back.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Message } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { messageParts, messageTags, type RowContext } from '../../lib/chat/row';
  import { t } from '../../lib/i18n/index.svelte';
  import MessageActions from './MessageActions.svelte';
  import MessageEditor from './MessageEditor.svelte';
  import MessageTags from './MessageTags.svelte';
  import Avatar from '../ui/Avatar.svelte';
  import { dialogue } from '../../lib/theme/dialogue.svelte';
  import { onSwipe } from '../../lib/ui/swipe';
  import Icon from '../ui/Icon.svelte';

  interface Props {
    m: Message;
    chat: ChatState;
    isLast: boolean;
    editing: boolean;
    onedit: (on: boolean) => void;
    onnewswipe: () => void;
    /** Asks for the shown reply again with a change; false if it was refused. */
    onrevise: (instruction: string) => Promise<boolean>;
    /** Picking messages to delete: the row shows a checkbox and a click toggles it. */
    selecting?: boolean;
    selected?: boolean;
    /** Toggle this message; `extend` (Shift) picks the run from the last one picked. */
    onselect?: (extend: boolean) => void;
    /** Start picking, with this message picked. */
    onstartselect?: () => void;
    /** The chat summary stands in for this message, so the model does not get it. */
    covered?: boolean;
    /** Counted from the chat's first message, for commands that take a range. */
    number?: number | null;
  }
  let { m, chat, isLast, editing, onedit, onnewswipe, onrevise, selecting = false, selected = false, onselect, onstartselect, covered = false, number = null }: Props = $props();

  const streaming = $derived(m.status === 'streaming' || m.status === 'queued');
  /** The character whose dialogue color this row shows. */
  const speaker = $derived(m.author_kind === 'character' ? m.author_id : null);
  $effect(() => {
    if (speaker !== null) dialogue.need(speaker);
  });
  let showActions = $state(false);
  let open = $state<Record<string, boolean>>({});

  const row: RowContext = {
    get m() { return m; },
    get chat() { return chat; },
    get isLast() { return isLast; },
    get covered() { return covered; },
    get editing() { return editing; },
    get streaming() { return streaming; },
    startEdit: () => onedit(true),
    revise: (instruction) => onrevise(instruction),
    newSwipe: () => onnewswipe(),
    startSelect: () => onstartselect?.(),
    isOpen: (tag) => open[tag] ?? false,
    toggle: (tag) => (open[tag] = !open[tag]),
  };

  const isReply = $derived(m.author_kind === 'character');
  // A greeting written for a group is the narrator's: it has alternates, but no model writes more.
  const swipes = $derived((isReply && isLast) || m.swipe_count > 1);
  const atEnd = $derived(m.active_swipe + 1 >= m.swipe_count);

  function swipe(dir: -1 | 1) {
    if (dir === -1 && m.active_swipe === 0) return;
    if (dir === 1 && atEnd) {
      if (isLast && isReply) onnewswipe();
    } else void chat.selectSwipe(m, m.active_swipe + dir);
  }
</script>

<!-- A finger swipe on the last reply steps through its alternates, as Left and Right do in the message box.
     While picking, a click on the row toggles it; the keyboard uses the row's checkbox. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<article
  {@attach onSwipe(
    (dir) => swipe(dir),
    () => isLast && swipes && !streaming && !editing,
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
  <div class="main" style:--dialogue={speaker === null ? null : dialogue.shown(speaker)}>
    <header>
      {#if m.author_kind === 'character' && m.author_id !== null}
        <button class="name link" title={t('common.avatar.openCard', { name: m.author_name })} onclick={() => app.open({ kind: 'character', id: m.author_id! })}>{m.author_name}</button>
      {:else}
        <span class="name">{m.author_name}</span>
      {/if}
      <MessageTags {row} />
      <span class="spacer"></span>
      {#if number !== null}<span class="number" title={t('chat.message.number', { number })}>#{number}</span>{/if}
      {#if !editing && !streaming && !selecting}
        <button class="icon" aria-label={t('chat.message.actions')} title={t('chat.message.actions')} aria-expanded={showActions} onclick={() => (showActions = !showActions)}><Icon name="more" /></button>
      {/if}
    </header>
    {#if showActions && !selecting}
      <div {@attach closable(() => (showActions = false))}>
        <MessageActions {row} onclose={() => (showActions = false)} />
      </div>
    {/if}
    {#each messageTags as { id, panel } (id)}
      {#if panel && open[id] && (panel.shown?.(row) ?? true)}<panel.component {row} />{/if}
    {/each}
    {#each messageParts as part (part.kind)}
      {#if editing && part.kind === 'text'}
        <MessageEditor {m} {chat} ondone={() => onedit(false)} />
      {:else}
        <part.component {row} />
      {/if}
    {/each}
    {#if swipes && !streaming}
      <div class="swipes">
        <button class="icon" aria-label={t('terms.swipe.previous')} disabled={m.active_swipe === 0} onclick={() => swipe(-1)}>‹</button>
        <button class="muted count" aria-label={t('terms.swipe.overviewAt', { index: m.active_swipe + 1, total: m.swipe_count })} title={t('terms.swipe.overview')} aria-expanded={open.swipes ?? false} onclick={() => row.toggle('swipes')}>{m.active_swipe + 1}/{m.swipe_count}</button>
        <button class="icon" aria-label={isLast && isReply && atEnd ? t('terms.swipe.new') : t('terms.swipe.next')} disabled={atEnd && !(isLast && isReply)} onclick={() => swipe(1)}>›</button>
      </div>
    {/if}
  </div>
</article>

<style>
  .msg { display: flex; gap: 10px; padding: 10px 14px; font-family: var(--chat-font); font-size: var(--chat-font-size); border-bottom: 1px solid color-mix(in srgb, var(--border) 50%, transparent); }
  .msg.user { background: var(--user-bg); }
  .msg.sys { font-style: italic; }
  /* Messages the model does not get step back by color, not by fading the
     row: that took speech and labels below what can be read. */
  .msg.hiddenmsg .name, .msg.hiddenmsg :global(.md:not(.src)),
  .msg.summarized .name, .msg.summarized :global(.md:not(.src)) { color: var(--muted); }
  .msg.hiddenmsg > :global(.avatar), .msg.summarized > :global(.avatar) { opacity: 0.55; }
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
  .spacer { flex: 1; }
  .number { color: var(--muted); font-size: var(--text-xs); font-style: normal; font-variant-numeric: tabular-nums; }
  .swipes { display: flex; align-items: center; gap: 4px; justify-content: flex-end; font-size: var(--text-md); }
  .swipes button { font-size: var(--text-2xl); }
  .swipes .count { font-size: var(--text-md); background: none; border: 0; padding: 4px 6px; cursor: pointer; }
  .swipes .count:hover, .swipes .count[aria-expanded='true'] { color: var(--text); }
</style>
