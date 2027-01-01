<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { trapFocus } from '../../lib/ui/focusTrap';
  import { onMount, tick, untrack } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http } from '../../lib/api/http';
  import type { Generation, Message } from '../../lib/api/types';
  import { chatState, textOf } from '../../lib/chat/chat.svelte';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import { runCommand } from '../../lib/ext/press';
  import { execute, matchPersona, type CommandHost } from '../../lib/chat/commands';
  import { canFix, fixable as fixableOf, fixesLeft, MAX_FIXES } from '../../lib/chat/grammar.svelte';
  import { progressText, queue, type EditedPrompt, type ReplyKind } from '../../lib/chat/generation.svelte';
  import type { Button } from '../../lib/chat/quickReplies';
  import { ChatQuickReplies } from '../../lib/chat/quickReplies.svelte';
  import { search } from '../../lib/chat/search.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import VirtualList from '../ui/VirtualList.svelte';
  import CommandHelp from './CommandHelp.svelte';
  import Composer from './Composer.svelte';
  import GuideBar from './GuideBar.svelte';
  import HeardBy from './HeardBy.svelte';
  import MessageImages from './MessageImages.svelte';
  import MessageBody from './MessageBody.svelte';
  import UnsentMessage from './UnsentMessage.svelte';
  import GrammarProgress from './GrammarProgress.svelte';
  import MessageRow from './MessageRow.svelte';
  import ChatMenu from './ChatMenu.svelte';
  import ChatConnection from './ChatConnection.svelte';
  import { connectionInfo } from '../../lib/chat/connection.svelte';
  import MembersPanel from './MembersPanel.svelte';
  import PromptInspector from './PromptInspector.svelte';
  import TrackerPanel from './TrackerPanel.svelte';
  import QuickReplyBar from './QuickReplyBar.svelte';
  import QuickReplyEditor from './QuickReplyEditor.svelte';
  import SummaryNotice from './SummaryNotice.svelte';
  import MemoryNotice from './MemoryNotice.svelte';
  import MakeMemory from '../memory/MakeMemory.svelte';
  import TypingIndicator from './TypingIndicator.svelte';
  import IconButton from '../ui/IconButton.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { closable } from '../../lib/ui/back.svelte';
  import * as selection from '../../lib/chat/selection';
  import { heardByText } from '../../lib/chat/hearing';

  let { id, active }: { id: number; active: boolean } = $props();

  const chat = $derived(chatState(id));
  let editingId = $state<number | null>(null);
  let atBottom = $state(true);
  let list: VirtualList<Message> | undefined = $state();

  // A tab loads its chat the first time it is shown, not when it is opened
  // in the background (ARCHITECTURE.md 14, memory).
  $effect(() => {
    if (active) {
      void chat.ensureLoaded();
      // Untracked: it reads and replaces `pending`, so this effect would rerun
      // itself. The outbox calls it again on every later change.
      untrack(() => chat.syncPending());
    }
  });

  // Showing a tab puts the cursor back in its message box, on a desktop only:
  // on a phone it would raise the keyboard.
  $effect(() => {
    if (!active || window.matchMedia('(pointer: coarse)').matches) return;
    queueMicrotask(() => {
      const a = document.activeElement;
      // A tab switched by keyboard leaves focus in the hidden tab's box for a
      // moment (the browser drops it later), so that box does not count.
      if (!a || a === document.body || a.closest('.pane.hidden') || !a.closest('input, textarea, [contenteditable]')) composer?.focusBox();
    });
  });

  const conflict = $derived(chat.conflict);
  const lastId = $derived(chat.messages[chat.messages.length - 1]?.id);

  const gen = $derived(chat.gen);

  // Picking several messages at once, to delete (#479) or remember (MEM-02). Null when not picking.
  let picked = $state<Set<number> | null>(null);
  let anchor: number | null = null;
  /** Messages that can be picked, in path order: not ones still being written. */
  const pickable = $derived(chat.messages.filter((m) => m.status !== 'streaming' && m.status !== 'queued').map((m) => m.id));
  const pickedIds = $derived(picked ? selection.ordered(picked, pickable) : []);

  function startSelect(id: number) {
    editingId = null;
    picked = new Set([id]);
    anchor = id;
  }

  function pick(id: number, extend: boolean) {
    if (!picked) return;
    picked = selection.toggle(picked, pickable, id, anchor, extend);
    anchor = id;
  }

  /** The messages a memory is about to be made of. */
  let remembering = $state.raw<ReturnType<typeof selection.span>>(null);
  /** Facts are looked for in them instead. */
  let findingFacts = $state(false);
  function remember(facts: boolean) {
    if (!picked) return;
    findingFacts = facts;
    remembering = selection.span(picked, pickable);
  }

  function stopSelect() {
    picked = null;
    anchor = null;
  }

  const fixable = $derived(picked ? chat.messages.filter((m) => picked!.has(m.id) && canFix(m)) : []);

  async function fixPicked() {
    try {
      await chat.fixGrammar(fixable);
      stopSelect();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function deletePicked() {
    const ids = pickedIds;
    if (ids.length === 0) return;
    if (!(await askConfirm(t('chat.select.confirm', { count: ids.length }), { confirm: t('chat.select.delete') }))) return;
    // Deleting the newest message moves the chat's end back, so undo puts it where it was.
    const endAt = lastId !== undefined && ids.includes(lastId) ? lastId : null;
    const done = await chat.deleteMessages(ids);
    stopSelect();
    if (done.length) {
      app.toast(t('chat.message.deleted', { count: done.length }), 'info', { label: t('common.action.undo'), run: () => void chat.restoreMessages(done, endAt) });
    }
  }

  /** From this width on the chat keeps a readable column next to the tracker panel. */
  const PANEL_FITS = 780;
  let chatWidth = $state(0);
  let panelFits = $state(false);
  $effect(() => {
    // A hidden tab measures 0, which says nothing about how it will be shown.
    if (chatWidth > 0) panelFits = chatWidth >= PANEL_FITS;
  });
  const beside = $derived(panelFits && chat.trackers.open);

  let inspecting = $state(false);
  let showMembers = $state(false);
  /** In a group: write the next message as this member instead of as you. */
  let writeAs = $state<number | 'narrator' | 'system' | null>(null);
  /** In a group: who hears the next message; empty for everybody. */
  let hearers = $state.raw<number[]>([]);
  let pickingHearers = $state(false);
  const group = $derived(chat.kind === 'group');

  /** For one message only: forgotten, it would keep the next ones from everybody. */
  function takeHearers(): number[] {
    const taken = group ? hearers : [];
    hearers = [];
    pickingHearers = false;
    return taken;
  }
  const speakers = $derived(chat.activeMembers.filter((m) => !m.muted));

  $effect(() => {
    if (!active) return;
    const shown = chat;
    // They read what they then replace, which would run this again, forever.
    untrack(() => {
      void shown.loadSettings();
      void shown.summary.load();
      void shown.memories.load();
      void shown.fixes.load();
    });
  });

  // ---- an instruction for the next reply (AST-01) --------------------------

  /** What the next reply asked for here should do. Kept here so it outlives the bar while a message is edited. */
  let guide = $state('');
  let guiding = $state(false);
  const guideKey = $derived(`guide:${id}`);

  onMount(async () => {
    const saved = await loadDraft(guideKey);
    if (saved && !guide) {
      guide = saved;
      guiding = true;
    }
  });

  function stopGuiding() {
    guide = '';
    guiding = false;
    clearDraft(guideKey);
  }

  /** The last reply asked for here, to try again on the default connection. */
  let lastAsk = $state<{ kind: ReplyKind; target?: number; prompt?: EditedPrompt; instruction: string; reviseRev?: number } | null>(null);

  /** Asks for a reply. Buttons and slash commands both come through here.
   *  The instruction bar's text goes along unless `instruction` is given; pass '' for none. */
  async function request(kind: ReplyKind, target?: number, prompt?: EditedPrompt, connectionId?: number, instruction = guide.trim(), reviseRev?: number) {
    chat.genError = null;
    chat.failedGen = null;
    lastAsk = { kind, target, prompt, instruction, reviseRev };
    // Writing an earlier reply again happens where the user is reading.
    const earlier = kind === 'swipe' && target !== undefined && target !== lastId;
    await queue.generate(chat.id, kind, target, prompt, connectionId, instruction, reviseRev);
    // Used up only once the server has it, and only if it was not rewritten meanwhile.
    if (instruction && guide.trim() === instruction) stopGuiding();
    if (kind !== 'impersonate' && !earlier) list?.scrollToBottom();
  }

  /** Asks for the shown reply again with a change (AST-07). */
  async function revise(m: Message, instruction: string, connectionId?: number) {
    try {
      await request('swipe', m.id, undefined, connectionId, instruction, m.rev);
    } catch (e) {
      // Changed on another device: show that version, so what gets revised next is what is read.
      if (e instanceof ApiError && e.code === 'conflict' && e.current) {
        chat.replaceMessage(e.current as Message);
        throw new Error(t('chat.revise.changed'));
      }
      throw e;
    }
  }

  async function tryRevise(m: Message, instruction: string, connectionId?: number): Promise<boolean> {
    try {
      await revise(m, instruction, connectionId);
      return true;
    } catch (e) {
      chat.genError = errText(e);
      void connectionInfo.load(chat.id);
      return false;
    }
  }

  /** Revises the original again: the failed attempt left its own swipe on top. */
  async function retryRevision(g: Generation, connectionId: number) {
    const find = () => chat.messages.find((m) => m.id === g.message_id);
    let m = find();
    // Removing a swipe renumbers the rest, so the original's number may be
    // another's by now. Then the one shown is revised.
    const original = m && m.swipe_count === (g.swipe_index ?? -1) + 1 ? g.revised_swipe : null;
    if (m && original !== null && m.active_swipe !== original) {
      await chat.selectSwipe(m, original);
      m = find();
      if (m?.active_swipe !== original) return;
    }
    if (m) await tryRevise(m, g.instruction ?? '', connectionId);
  }

  async function ask(kind: ReplyKind, target?: number, prompt?: EditedPrompt, connectionId?: number, instruction?: string, reviseRev?: number) {
    try {
      await request(kind, target, prompt, connectionId, instruction, reviseRev);
    } catch (e) {
      chat.genError = errText(e);
      void connectionInfo.load(chat.id);
    }
  }

  // A message can be delivered long after it was typed, so the outbox says when
  // to ask for its reply; this view adds its instruction bar and errors.
  $effect(() => {
    const c = chat;
    const askReply = () => ask('new');
    c.askReply = askReply;
    return () => {
      if (c.askReply === askReply) c.askReply = null;
    };
  });

  /** The user default, offered when this chat's own connection failed. */
  const fallback = $derived(chat.genError ? connectionInfo.fallbackFor(chat.id) : null);

  /** Tries the failed reply again on the default, for that reply only. */
  function retryOnDefault() {
    if (!fallback) return;
    const g = chat.failedGen;
    if (g && g.message_id !== null && g.revised_swipe !== null) {
      void retryRevision(g, fallback.id);
    } else if (g && g.message_id !== null) {
      void ask(g.kind === 'continue' ? 'continue' : 'swipe', g.message_id, undefined, fallback.id, g.instruction ?? '');
    } else if (g) {
      void ask(g.kind, undefined, undefined, fallback.id, g.instruction ?? '');
    } else if (lastAsk) {
      void ask(lastAsk.kind, lastAsk.target, lastAsk.prompt, fallback.id, lastAsk.instruction, lastAsk.reviseRev);
    }
  }

  // A search result asked to show a message here (CHAT-12).
  let flashId = $state<number | null>(null);
  $effect(() => {
    if (!active || chat.loading || chat.messages.length === 0 || search.jumps[id] === undefined) return;
    const target = search.take(id)!;
    void reveal(target);
  });

  async function reveal(messageId: number) {
    // Older pages load until the message is there or the chat runs out.
    for (let i = 0; i < 200 && !chat.messages.some((m) => m.id === messageId); i++) {
      if (!(await chat.loadOlder())) break;
    }
    if (!chat.messages.some((m) => m.id === messageId)) {
      app.toast(t('chat.view.otherBranch'), 'info', {
        label: t('chat.view.switchToIt'),
        run: () => void chat.goTo(messageId).then(() => search.jump(id, messageId)),
      });
      return;
    }
    await tick();
    list?.scrollToKey(messageId);
    flashId = messageId;
    setTimeout(() => {
      if (flashId === messageId) flashId = null;
    }, 2500);
  }

  /** A finished reply, or a greeting with alternates the narrator tells. */
  function hasSwipes(m: Message): boolean {
    return (m.author_kind === 'character' || m.swipe_count > 1) && m.status !== 'streaming' && m.status !== 'queued';
  }

  /** Arrow keys in the empty message box (UI-08), as in SillyTavern. */
  function arrow(k: 'up' | 'left' | 'right'): boolean {
    const msgs = chat.messages;
    if (k === 'up') {
      const mine = [...msgs].reverse().find((m) => m.author_kind === 'user' && m.status !== 'streaming');
      if (!mine) return false;
      editingId = mine.id;
      return true;
    }
    const last = msgs[msgs.length - 1];
    if (!last || !hasSwipes(last)) return false;
    if (k === 'left') {
      if (last.active_swipe === 0) return false;
      void chat.selectSwipe(last, last.active_swipe - 1);
    } else if (last.active_swipe + 1 >= last.swipe_count) {
      if (last.author_kind !== 'character') return false;
      void ask('swipe', last.id);
    } else {
      void chat.selectSwipe(last, last.active_swipe + 1);
    }
    return true;
  }

  async function stop() {
    if (!gen) return;
    try {
      await queue.cancel(gen);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function sendNow(text: string, images: string[] = []): Promise<void> {
    if (writeAs !== null) {
      const sent = chat.sendAs(writeAs, text, images, takeHearers());
      list?.scrollToBottom();
      await sent;
      return;
    }
    const sent = chat.send(text, images, true, takeHearers());
    list?.scrollToBottom();
    // Sending asks for a reply, as people expect; a failed send asks for nothing.
    if (await sent) await chat.replyAsked;
  }

  /** Stores a message as yourself and asks for no reply, so several can be written before one answer. */
  async function addNow(text: string, images: string[] = []): Promise<void> {
    if (writeAs !== null) {
      const sent = chat.sendAs(writeAs, text, images, takeHearers());
      list?.scrollToBottom();
      await sent;
      return;
    }
    const sent = chat.send(text, images, false, takeHearers());
    list?.scrollToBottom();
    await sent;
  }

  // ---- image attachments (MED-01) ------------------------------------------

  /** Files are being dragged over the chat. */
  let dropping = $state(false);
  /** The model that will reply, named when it cannot see images. */
  const blindModel = $derived.by(() => {
    const c = connectionInfo.get(chat.id)?.connection;
    return c && c.available && !c.vision ? (c.name ?? null) : null;
  });

  function dragOver(e: DragEvent) {
    if (!e.dataTransfer?.types.includes('Files')) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
    dropping = true;
  }

  function drop(e: DragEvent) {
    if (!e.dataTransfer?.types.includes('Files')) return;
    e.preventDefault();
    dropping = false;
    void composer?.addFiles(Array.from(e.dataTransfer.files));
  }

  function send(text: string, images: string[] = []) {
    sendNow(text, images).catch((e: unknown) => app.toast(errText(e), 'error'));
  }

  function add(text: string, images: string[] = []) {
    addNow(text, images).catch((e: unknown) => app.toast(errText(e), 'error'));
  }

  // ---- slash commands and quick replies (UI-07) ----------------------------

  let composer: Composer | undefined = $state();
  let showHelp = $state(false);
  let editingReplies = $state(false);
  const replies = $derived(new ChatQuickReplies(chat));
  const replyButtons = $derived(replies.visible);

  $effect(() => {
    if (active) return replies.watch();
  });

  /** The last message when it is a finished reply, the one swipes act on. */
  function lastReply(): Message {
    const last = chat.messages[chat.messages.length - 1];
    if (!last || last.author_kind !== 'character' || last.status === 'streaming' || last.status === 'queued') {
      throw new Error(t('terms.swipe.notReply'));
    }
    return last;
  }

  // Each command calls what its button calls. Nothing here changes state
  // any other way.
  const host: CommandHost = {
    generate: (kind, instruction) => request(kind, undefined, undefined, undefined, instruction),
    regenerate: () => request('swipe', lastReply().id),
    revise: (instruction) => revise(lastReply(), instruction),
    async swipe(to) {
      const last = chat.messages[chat.messages.length - 1];
      if (to === 'new' || !last || !hasSwipes(last)) return request('swipe', lastReply().id);
      if (to === 'next') {
        if (last.active_swipe + 1 >= last.swipe_count) return request('swipe', lastReply().id);
        return chat.selectSwipe(last, last.active_swipe + 1);
      }
      const index = to === 'left' ? last.active_swipe - 1 : to.index;
      if (index < 0 || index >= last.swipe_count) {
        throw new Error(to === 'left' ? t('terms.swipe.first') : t('terms.swipe.range', { count: last.swipe_count }));
      }
      return chat.selectSwipe(last, index);
    },
    async stop() {
      if (gen) await queue.cancel(gen);
      else if (fixesLeft(id)) await chat.fixes.stop();
      else throw new Error(t('chat.view.nothingWriting'));
    },
    async persona(name) {
      if (name === null) {
        await chat.setSetting('persona', null);
        app.toast(t('chat.view.personaDefault'));
        return;
      }
      const found = matchPersona(await http.get<{ id: number; name: string }[]>('/api/personas'), name);
      if (typeof found === 'string') throw new Error(found);
      await chat.setSetting('persona', found.id);
      app.toast(t('chat.view.personaSet', { name: found.name }));
    },
    async sendAs(who, text) {
      const sent = chat.sendAs(who, text, [], takeHearers());
      list?.scrollToBottom();
      await sent;
    },
    send: sendNow,
    async setHidden(range, hidden) {
      const picked = range === 'last' ? chat.messages.slice(-1) : range === 'all' ? await chat.numbered(1, Infinity) : await chat.numbered(range.from, range.to);
      if (picked.length === 0) {
        const from = typeof range === 'object' ? range.from : 0;
        const to = typeof range === 'object' ? range.to : 0;
        throw new Error(from === to ? t('commands.error.noMessage', { number: String(from) }) : t('commands.error.noMessages', { from: String(from), to: String(to) }));
      }
      for (const m of picked) if (!(await chat.setHidden(m, hidden))) throw new Error(chat.error ?? '');
    },
    async fixGrammar(range, mine) {
      const last = await chat.count();
      const { from, to } = typeof range === 'object' ? range : { from: range === 'last' ? last : 1, to: last };
      if (to > last) throw new Error(t('commands.error.pastEnd', { number: String(to), last: String(last) }));
      const count = to - from + 1;
      if (count > MAX_FIXES) throw new Error(t('commands.error.tooMany', { name: 'fix-grammar', max: MAX_FIXES, count }));
      const { fix, skipped } = fixableOf(await chat.numbered(from, to), mine);
      if (fix.length === 0) throw new Error(t('chat.grammar.nothing'));
      // Before the request: a fast model can be done before its answer is here.
      app.grammarNotice.skip(id, skipped);
      try {
        await chat.fixGrammar(fix);
      } catch (e) {
        app.grammarNotice.skip(id, -skipped);
        throw e;
      }
    },
    help: () => (showHelp = true),
    extension: (name, arg) => runCommand(name, arg, id),
  };

  const command = (text: string) => execute(text, host);

  async function quickReply(b: Button) {
    // The row offers only buttons that can run; this covers one edited in another tab mid-press.
    if (!b.state.runnable) return;
    if (b.state.command) {
      const failed = await command(b.reply.text);
      if (failed) composer?.showError(failed);
    } else if (b.reply.send) {
      send(b.reply.text);
    } else {
      composer?.insert(b.reply.text);
    }
  }

  function loadOlder() {
    if (chat.hasMore && !chat.loadingOlder) void chat.loadOlder();
  }
</script>

<div
  class={['chat', { dropping, beside }]}
  bind:clientWidth={chatWidth}
  role="presentation"
  ondragover={dragOver}
  ondragleave={(e) => { if (e.currentTarget === e.target) dropping = false; }}
  ondrop={drop}
>
  {#if dropping}<div class="drop-hint" aria-hidden="true">{t('chat.attach.drop')}</div>{/if}
  <div class="bar">
    <span class="title">{chat.activeMembers.map((m) => m.name).join(", ")}</span>
    <button class="icon" onclick={() => (showMembers = true)} aria-label={t('chat.view.charactersHint')}>
      {group ? t('chat.view.members', { count: chat.activeMembers.length }) : t('chat.view.characters')}
    </button>
    <ChatConnection {chat} />
    <ChatMenu {chat} />
  </div>
  {#if chat.error}
    <div class="banner err" role="alert">
      {chat.error}
      <button class="icon" onclick={() => ((chat.error = null), chat.reload())}>{t('chat.view.retry')}</button>
    </div>
  {/if}

  <div class="list">
    {#if chat.loading && chat.messages.length === 0}
      <p class="muted pad">{t('chat.view.loading')}</p>
    {:else}
      <VirtualList
        bind:this={list}
        bind:atBottom
        items={chat.messages}
        key={(m) => m.id}
        {active}
        onneartop={loadOlder}
      >
        {#snippet row(m)}
          {const at = $derived(chat.messages.findIndex((x) => x.id === m.id))}
          <div class={{ flash: flashId === m.id }}>
          <MessageRow
            {m}
            {chat}
            isLast={m.id === lastId}
            editing={editingId === m.id}
            onedit={(on) => (editingId = on ? m.id : null)}
            onnewswipe={() => ask('swipe', m.id)}
            onrevise={(instruction) => tryRevise(m, instruction)}
            selecting={picked !== null}
            selected={picked?.has(m.id) ?? false}
            onselect={(extend) => pick(m.id, extend)}
            onstartselect={() => startSelect(m.id)}
            covered={chat.summary.covered(at)}
            number={chat.earlier === null ? null : chat.earlier + at + 1}
          />
          </div>
        {/snippet}
        {#snippet footer()}
          {#each chat.pending as p (p.op_id)}
            <div class="pending">
              <UnsentMessage m={p}>
                {#if p.heard_by?.length}<p class="muted heard-by">{heardByText(chat.members, p.heard_by)}</p>{/if}
                <div class="md-wrap"><MessageBody text={chat.fillNames(p.text, { author_kind: p.send_as ?? 'user' })} /><MessageImages hashes={p.images ?? []} /></div>
              </UnsentMessage>
            </div>
          {/each}
          {#if gen?.progress}
            {const at = $derived(progressText(gen.progress))}
            <!-- Only the place is announced; the time changes too often. -->
            <div class="queued muted"><span role="status">{at.place}</span> {at.time ?? ''}</div>
          {:else}
            <TypingIndicator names={chat.typing} />
          {/if}
          {#if gen?.status === 'waiting'}<div class="queued muted" role="status">{t('chat.view.needsAnswer')}</div>{/if}
          {#if gen && gen.status === 'queued' && !gen.progress}
            <div class="queued muted">
              {queue.ahead(gen) === 0 ? t('chat.view.starting') : t('chat.view.waiting', { count: queue.ahead(gen) })}
              {#if queue.ahead(gen) > 0}<button class="icon" onclick={() => queue.move(gen)}>{t('chat.view.runNext')}</button>{/if}
            </div>
          {/if}
          {#if chat.messages[chat.messages.length - 1]?.status === 'interrupted'}
            <div class="interrupted">
              {t('chat.view.interrupted')}
              <button onclick={() => ask('continue')}>{t('chat.view.continue')}</button>
              <button onclick={() => ask('swipe')}>{t('chat.view.regenerate')}</button>
            </div>
          {/if}
        {/snippet}
      </VirtualList>
    {/if}
    {#if chat.hasMore && chat.loadingOlder}<div class="older muted">{t('chat.view.loadingOlder')}</div>{/if}
    {#if !atBottom}
      <button class="jump" aria-label={t('chat.view.jumpNewest')} onclick={() => list?.scrollToBottom()}>↓</button>
    {/if}
  </div>

  <!-- While a message is being edited the input bar steps aside, so the
       phone keyboard does not cover the edit box (UI-12). -->
  {#if picked !== null}
    <div class="select-bar" role="toolbar" aria-label={t('chat.select.toolbar')} {@attach closable(stopSelect)}>
      <span class="count" aria-live="polite">{pickedIds.length ? t('chat.select.count', { count: pickedIds.length }) : t('chat.select.none')}</span>
      <span class="spacer"></span>
      <button disabled={!selection.hasGaps(picked, pickable)} title={t('chat.select.rangeHint')} onclick={() => picked && (picked = selection.fillRange(picked, pickable))}>{t('chat.select.range')}</button>
      <button disabled={pickedIds.length === 0} onclick={() => remember(false)}>{t('memory.make.action')}</button>
      <button disabled={pickedIds.length === 0} onclick={() => remember(true)}>{t('memory.facts.make')}</button>
      <button disabled={fixable.length === 0} title={t('chat.grammar.hint')} onclick={() => void fixPicked()}>{t('chat.grammar.open')}</button>
      <button onclick={stopSelect}>{t('common.action.cancel')}</button>
      <IconButton icon="trash" label={t('chat.select.delete')} danger disabled={pickedIds.length === 0} onclick={() => void deletePicked()} />
    </div>
  {:else if editingId === null}
    <div class="composer-wrap">
      <SummaryNotice {chat} />
      <MemoryNotice {chat} />
      <GrammarProgress {chat} />
      {#if chat.genError}
        <div class="gen-error error" role="alert">
          {chat.genError}
          {#if fallback && (chat.failedGen || lastAsk)}<button onclick={retryOnDefault}>{t('chat.connection.retryWith', { name: fallback.name })}</button>{/if}
          {#if /connection/i.test(chat.genError)}<button onclick={(e) => app.openSettingsPage('connections', e)}>{t('chat.view.openConnections')}</button>{/if}
          <button class="icon" aria-label={t('common.action.dismiss')} onclick={() => (chat.genError = null)}>✕</button>
        </div>
      {/if}
      {#if group}
        <div class="speakers" aria-label={t('chat.group.label')}>
          <span class="muted">{t('chat.group.nextFrom')}</span>
          {#each speakers as m (m.character_id)}
            <button class="chip" disabled={!!gen} onclick={() => ask('new', m.character_id)} title={t('chat.group.askToReply', { name: m.name })}>{m.name}</button>
          {/each}
          <span class="spacer"></span>
          <label class="muted">{t('chat.group.writeAs')}
            <Select
              value={writeAs === null ? '' : String(writeAs)}
              label={t('chat.group.writeAsLabel')}
              options={[
                { value: '', label: t('chat.group.you') },
                ...chat.activeMembers.map((m) => ({ value: String(m.character_id), label: m.name })),
                { value: 'narrator', label: t('chat.group.narrator') },
                { value: 'system', label: t('chat.group.system') }
              ]}
              onchange={(v) => (writeAs = v === '' ? null : v === 'narrator' || v === 'system' ? v : Number(v))}
            />
          </label>
          <button class={['chip', { private: hearers.length > 0 }]} aria-expanded={pickingHearers} onclick={() => (pickingHearers = !pickingHearers)}>
            {hearers.length ? heardByText(chat.members, hearers) : t('chat.heardBy.all')}
          </button>
          {#if pickingHearers}
            <div class="hearers">
              <HeardBy members={chat.members} author={typeof writeAs === 'number' ? writeAs : null} value={hearers} onchange={(v) => (hearers = v)} />
            </div>
          {/if}
        </div>
      {/if}
      {#if replyButtons.length > 0}
        <QuickReplyBar buttons={replyButtons} onrun={(b) => void quickReply(b)} onedit={() => (editingReplies = true)} />
      {/if}
      {#if guiding}
        <GuideBar
          bind:value={guide}
          busy={!!gen}
          oninput={(v) => saveDraft(guideKey, v)}
          onenter={() => composer?.submit()}
          onimpersonate={() => ask('impersonate')}
          onclose={stopGuiding}
        />
      {/if}
      <Composer bind:this={composer} chatId={id} draftKey={`chat:${id}`} onsend={send} onadd={add} ongenerate={(k) => ask(k)} onstop={stop} onguide={() => (guiding = true)} oninspect={() => (inspecting = true)} oncommand={command} onquickreplies={() => (editingReplies = true)} busy={!!gen} onarrow={arrow} {blindModel} />
    </div>
  {/if}

  {#if showMembers}
    <MembersPanel {chat} onclose={() => (showMembers = false)} />
  {/if}

  {#if showHelp}
    <CommandHelp onclose={() => (showHelp = false)} />
  {/if}

  {#if editingReplies}
    <QuickReplyEditor {replies} onclose={() => (editingReplies = false)} />
  {/if}

  {#if inspecting}
    <PromptInspector chatId={id} instruction={guide.trim()} onclose={() => (inspecting = false)} onsend={(k, p) => ((inspecting = false), ask(k, undefined, p))} />
  {/if}

  {#if conflict}
    <div class="modal" role="dialog" aria-modal="true" aria-labelledby="conflict-title" {@attach trapFocus()}>
      <div class="dialog">
        <h2 id="conflict-title">{t('chat.conflict.title')}</h2>
        <p class="muted">{t('chat.conflict.body')}</p>
        {#if conflict.theirs}
          <h3>{t('chat.conflict.theirs')}</h3>
          <div class="cmp"><MessageBody text={textOf(conflict.theirs)} /></div>
        {/if}
        <h3>{t('chat.conflict.mine')}</h3>
        <div class="cmp"><MessageBody text={conflict.mine} /></div>
        <div class="row">
          <button onclick={() => chat.keepTheirs()}>{t('chat.conflict.keepTheirs')}</button>
          <button class="primary" onclick={() => chat.keepMineAsSwipe()}>{t('terms.swipe.keepMine')}</button>
          <button onclick={() => navigator.clipboard?.writeText(conflict.mine)}>{t('chat.conflict.copyMine')}</button>
        </div>
      </div>
    </div>
  {/if}
  {#if chat.trackers.open}
    <TrackerPanel {chat} beside={panelFits} onclose={() => (chat.trackers.open = false)} />
  {/if}
  {#if remembering}
    <MakeMemory
      {chat}
      ids={remembering.ids}
      gaps={remembering.gaps}
      facts={findingFacts}
      onclose={() => (remembering = null)}
      onstarted={() => {
        remembering = null;
        stopSelect();
        void chat.memories.show();
      }}
    />
  {/if}
</div>

<style>
  .chat { position: relative; display: flex; flex-direction: column; height: 100%; min-height: 0; padding-bottom: var(--kb); }
  /* The width of the tracker panel. */
  .chat.beside { padding-right: 340px; }
  .drop-hint { position: absolute; inset: 8px; z-index: 20; display: grid; place-items: center; border: 2px dashed var(--accent); border-radius: var(--radius); background: var(--scrim); color: var(--on-scrim); font-weight: 600; pointer-events: none; }
  .list { position: relative; flex: 1; min-height: 0; }
  .pad { padding: 16px; }
  .banner { padding: 6px 12px; font-size: var(--text-md); background: var(--danger-bg); }
  .pending { padding: 10px 14px 10px 60px; background: var(--user-bg); font-family: var(--chat-font); font-size: var(--chat-font-size); }
  .pending .md-wrap { opacity: 0.75; }
  .queued { display: flex; gap: 8px; align-items: center; padding: 6px 16px; font-size: var(--text-md); }
  .gen-error { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 8px 14px; font-size: var(--text-md); }
  .interrupted { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 8px 14px; color: var(--quote); font-size: var(--text-md); }
  .older { position: absolute; top: 6px; left: 50%; transform: translateX(-50%); font-size: var(--text-sm); background: var(--panel); padding: 2px 10px; border-radius: var(--radius); }
  .jump { position: absolute; right: 14px; bottom: 12px; border-radius: 50%; width: 40px; height: 40px; padding: 0; box-shadow: 0 2px 10px var(--shadow); }
  .bar { display: flex; align-items: center; gap: 8px; padding: 4px 10px; border-bottom: 1px solid var(--border); font-size: var(--text-md); flex: none; }
  .bar .title { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .speakers { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; padding: 6px 8px 0; font-size: var(--text-md); border-top: 1px solid var(--border); background: var(--bg-2); }
  .speakers .spacer { flex: 1; }
  .chip { border-radius: var(--radius-lg); padding: 2px 10px; font-size: var(--text-md); }
  .chip.private { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 22%, transparent); }
  .hearers { flex-basis: 100%; }
  .heard-by { margin: 0 0 4px; font-size: var(--text-sm); }
  .select-bar { flex: none; display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 8px 12px calc(8px + var(--safe-b)); border-top: 1px solid var(--border); background: var(--bg-2); font-size: var(--text-lg); }
  .select-bar .spacer { flex: 1; }
  .composer-wrap { flex: none; padding-bottom: var(--safe-b); }
  :global(.kb-open) .composer-wrap { padding-bottom: 0; }
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 16px; width: min(640px, 100%); max-height: 90%; overflow-y: auto; }
  .dialog h2 { margin: 0 0 6px; font-size: var(--text-2xl); }
  .dialog h3 { margin: 12px 0 4px; font-size: var(--text-lg); color: var(--muted); }
  .cmp { background: var(--bg-2); border-radius: var(--radius-md); padding: 8px; max-height: 30vh; overflow-y: auto; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 12px; justify-content: flex-end; }
  .flash { animation: flash 2.5s ease-out; }
  @keyframes flash { 0%, 40% { background: color-mix(in srgb, var(--accent) 22%, transparent); } 100% { background: transparent; } }
</style>
