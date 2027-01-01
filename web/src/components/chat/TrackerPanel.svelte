<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The trackers of a chat (MEM-09, #855): what they say at its newest
     message, the update on its way, and which ones are on. It stands beside
     the chat where there is room, and is a sheet over it elsewhere. All of it
     is on the server, except what is typed and not saved yet, which the
     chat's `trackers` keep. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import type { Attachment } from 'svelte/attachments';
  import LongChatRow from '../memory/LongChatRow.svelte';
  import Icon from '../ui/Icon.svelte';
  import TrackerCard from './TrackerCard.svelte';
  import TrackerEditor from './TrackerEditor.svelte';
  import { app } from '../../lib/app.svelte';
  import type { ChatEventPayload, Connection, GenerationEvent, SettingEvent, Tracker, TrackerTemplate } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { freeName, stage, TRACKER_JOBS } from '../../lib/chat/trackers.svelte';
  import { connectionList } from '../../lib/connections/list';
  import { t } from '../../lib/i18n/index.svelte';
  import { attempt } from '../../lib/memory/ops';
  import { CHAT_TRACKER_KEYS, longChats } from '../../lib/settings/longChats';
  import { back } from '../../lib/ui/back.svelte';
  import { modal } from '../../lib/ui/modal.svelte';

  let { chat, beside, onclose }: { chat: ChatState; beside: boolean; onclose: () => void } = $props();

  const uid = $props.id();
  const trackers = $derived(chat.trackers);
  const view = $derived(trackers.view);
  const update = $derived(view?.update ?? null);
  const at = $derived(update && stage(update));
  const names = $derived((update?.trackers ?? []).flatMap((id) => trackers.list.find((x) => x.tracker.id === id)?.tracker.name ?? []).join(', '));
  const now = $derived(longChats(chat.settings, app.userSettings));

  let templates = $state.raw<TrackerTemplate[]>([]);
  let connections = $state.raw<Connection[]>([]);
  let busy = $state(false);
  /** The tracker being edited; null inside is a new one. */
  let editing = $state.raw<{ tracker: Tracker | null } | null>(null);

  /** Whether an event can change what the panel shows. */
  function concerns(e: Parameters<Parameters<typeof app.onAnyEvent>[0]>[0]): boolean {
    switch (e.kind) {
      case 'chat':
        return (e.payload as ChatEventPayload).chat_id === chat.id;
      case 'chat_tracker':
        return (e.payload as { chat_id: number }).chat_id === chat.id;
      case 'generation': {
        const g = (e.payload as GenerationEvent).generation;
        return g.owner === TRACKER_JOBS && g.chat_id === chat.id;
      }
      case 'trash':
        return (e.payload as { kind: string }).kind === 'tracker';
      case 'setting':
        return /^tracker_|connection/.test((e.payload as SettingEvent).key);
      default:
        return ['tracker', 'connection', 'copy'].includes(e.kind);
    }
  }

  onMount(() => {
    void trackers.load();
    void trackers.templates().then((all) => (templates = all), () => undefined);
    void connectionList().then((all) => (connections = all));
    let timer: ReturnType<typeof setTimeout> | undefined;
    const soon = () => {
      clearTimeout(timer);
      timer = setTimeout(() => void trackers.load(), 50);
    };
    const stopEvents = app.onAnyEvent((e) => {
      if (concerns(e)) soon();
    });
    const stopReload = app.onReload(soon);
    return () => {
      clearTimeout(timer);
      stopEvents();
      stopReload();
    };
  });

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    await attempt(fn);
    busy = false;
  }

  const add = (x: TrackerTemplate) =>
    run(() =>
      trackers.add(
        freeName(
          x.name,
          trackers.list.map((y) => y.tracker.name),
        ),
        x.fields,
      ),
    );

  let root: HTMLElement | undefined = $state();
  /** The chat's menu, where the panel was opened from. */
  const opener = () => root?.closest('.chat')?.querySelector<HTMLElement>('.bar [aria-haspopup="menu"]');

  function close() {
    const to = root?.contains(document.activeElement) ? opener() : null;
    onclose();
    to?.focus();
  }

  /** The panel beside the chat takes the focus when it opens, and lets Tab leave it. */
  const besideChat: Attachment<HTMLElement> = (el) => {
    el.querySelector<HTMLElement>('h2')?.focus();
    const key = (e: KeyboardEvent) => {
      // Something open on top of it closes first.
      if (e.key !== 'Escape' || e.defaultPrevented || back.top(true)) return;
      e.stopPropagation();
      close();
    };
    el.addEventListener('keydown', key);
    return () => el.removeEventListener('keydown', key);
  };
</script>

{#snippet content()}
  <header>
    <h2 id="{uid}-title" tabindex="-1">{t('trackers.title')}</h2>
    <button class="icon" onclick={close} aria-label={t('trackers.close')}>✕</button>
  </header>
  <p class="muted small">{t('trackers.about')}</p>
  {#if trackers.error}<p class="error" role="alert">{trackers.error}</p>{/if}
  {#if !view}
    {#if !trackers.error}<p class="muted">{t('common.state.loading')}</p>{/if}
  {:else}
    {#if trackers.on.length}
      <section class="status" aria-label={t('trackers.status.label')} data-testid="tracker-status">
        <div role="status">
          {#if update && at === 'waiting'}<p>{t('trackers.status.waiting')}</p>{/if}
          {#if update && at === 'running'}<p>{t('trackers.status.running', { names })}</p>{/if}
          {#if update && at === 'failed'}<p class="error">{update.generation.error ? t('trackers.status.failed', { error: update.generation.error }) : t('trackers.status.interrupted')}</p>{/if}
          {#if update?.left}<p class="muted small">{t('trackers.status.left', { count: update.left })}</p>{/if}
        </div>
        {#if view.needs_a_person}<p class="muted small">{t('trackers.status.needsPerson')}</p>
        {:else if view.every === 0}<p class="muted small">{t('trackers.status.byHand')}</p>{/if}
        <div class="row">
          {#if update && at === 'failed'}
            <button disabled={busy} onclick={() => run(() => trackers.update())}>{t('common.action.retry')}</button>
            <button disabled={busy} onclick={() => run(() => trackers.putAway(update))}>{t('common.action.dismiss')}</button>
          {:else if update}
            <button disabled={busy} onclick={() => run(() => trackers.stop(update))}>{t('trackers.status.stop')}</button>
          {:else}
            <button disabled={busy || chat.head === null} title={trackers.upToDate ? t('trackers.status.againHint') : t('trackers.status.nowHint')} onclick={() => run(() => trackers.update())}>{trackers.upToDate ? t('trackers.status.again') : t('trackers.status.now')}</button>
          {/if}
        </div>
      </section>
    {/if}

    {#each trackers.list as x (x.tracker.id)}
      <TrackerCard {chat} entry={x} onedit={() => (editing = { tracker: x.tracker })} />
    {/each}

    <section aria-labelledby="{uid}-add">
      <h3 id="{uid}-add">{t('trackers.add.title')}</h3>
      <div class="row">
        {#each templates as x (x.key)}<button disabled={busy} onclick={() => void add(x)}>{x.name}</button>{/each}
        <button onclick={() => (editing = { tracker: null })}>{t('trackers.add.blank')}</button>
      </div>
    </section>

    <details>
      <summary class="drawn"><Icon name="settings" size={16} />{t('trackers.settings')}</summary>
      <p class="muted small">{t('trackers.settingsHint')}</p>
      <div class="rows">
        {#each CHAT_TRACKER_KEYS as key (key)}<LongChatRow setting={key} {now} {chat} {connections} />{/each}
      </div>
    </details>
  {/if}
{/snippet}

{#if beside}
  <aside class="panel" bind:this={root} aria-labelledby="{uid}-title" {@attach besideChat}>{@render content()}</aside>
{:else}
  <div class="modal" bind:this={root} {@attach modal(close, opener)} role="dialog" aria-modal="true" aria-labelledby="{uid}-title">
    <div class="panel sheet">{@render content()}</div>
  </div>
{/if}

{#if editing}
  <TrackerEditor {chat} tracker={editing.tracker} onclose={() => (editing = null)} />
{/if}

<style>
  .panel { box-sizing: border-box; background: var(--panel); padding: 12px 14px; overflow: hidden auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; align-content: start; }
  aside { position: absolute; top: 0; right: 0; bottom: 0; width: 340px; border-left: 1px solid var(--border); }
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; align-items: end; justify-items: center; z-index: 30; padding-bottom: var(--kb); }
  .sheet { width: min(680px, 100%); max-height: 88%; border: 1px solid var(--border); border-bottom: 0; border-radius: var(--radius) var(--radius) 0 0; padding-bottom: calc(14px + var(--safe-b)); }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-xl); flex: 1; }
  h2:focus { outline: none; }
  h3 { margin: 0 0 6px; font-size: var(--text-md); }
  p { margin: 0; overflow-wrap: anywhere; }
  .small { font-size: var(--text-sm); }
  .error { color: var(--danger); }
  .status { display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  .row { display: flex; flex-wrap: wrap; gap: 6px; }
  summary { cursor: pointer; font-size: var(--text-md); }
  summary > :global(svg) { display: inline-block; vertical-align: text-bottom; margin: 0 6px; }
  .rows > :global(* + *) { border-top: 1px solid var(--border); }
</style>
