<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The chat's own menu: rename, copy, branches, and who you speak as here
     (CHAT-05, CHAT-03, CHAT-06). -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import { closable } from '../../lib/ui/back.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { tabOverrides } from '../../lib/settings/tabOverrides.svelte';
  import { search } from '../../lib/chat/search.svelte';
  import { type Panel, registry } from '../../lib/ext/registry.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { trashChat } from '../../lib/chat/trashChat';
  import BranchTree from './BranchTree.svelte';
  import ChatLorebooks from './ChatLorebooks.svelte';
  import TabTweaks from './TabTweaks.svelte';
  import MemoryPanel from './MemoryPanel.svelte';
  import SummaryPanel from './SummaryPanel.svelte';
  import Icon from '../ui/Icon.svelte';

  let { chat }: { chat: ChatState } = $props();

  interface Persona {
    id: number;
    name: string;
    is_default: boolean;
  }

  let open = $state(false);
  let showTree = $state(false);
  let showTweaks = $state(false);
  let showBooks = $state(false);
  const tweaks = $derived(Object.keys(tabOverrides.get(chat.id)).length);
  let personas = $state<Persona[]>([]);
  let current = $state<Persona | null>(null);

  /** The dot that leads to a summary (#820) or a memory (MEM-02) that needs the user. */
  const attention = $derived(chat.summary.attention);
  const memories = $derived(chat.memories.attention);
  const menuLabel = $derived.by(() => {
    if (attention === 'draft') return t('summary.attention.menuDraft');
    if (memories === 'draft') return t('memory.attention.menuDraft');
    if (attention) return t('summary.attention.menuFailed');
    return memories ? t('memory.attention.menuFailed') : t('chat.menu.label');
  });

  const trackersOn = $derived(chat.trackers.on.length);
  function toggle() {
    open = !open;
    // The menu says how many are on.
    if (open) void chat.trackers.load();
  }

  const chosen = $derived(typeof chat.settings.persona?.value === 'number' ? (chat.settings.persona.value as number) : null);

  async function loadPersonas() {
    try {
      [personas, current] = await Promise.all([
        http.get<Persona[]>('/api/personas'),
        http.get<Persona | null>(`/api/chats/${chat.id}/persona`),
      ]);
    } catch {
      // The switch just stays empty.
    }
  }

  $effect(() => {
    void chosen;
    void loadPersonas();
  });

  async function setPersona(v: string) {
    try {
      await chat.setSetting('persona', v === '' ? null : Number(v));
      await loadPersonas();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function rename() {
    open = false;
    const title = await askText(t('chat.menu.renamePrompt'), { value: chat.title });
    if (!title || title === chat.title) return;
    try {
      await chat.rename(title);
      void app.loadChats();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function duplicate() {
    open = false;
    try {
      app.open({ kind: 'chat', id: await chat.duplicate() });
      void app.loadChats();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function openPanel(p: Panel, e: MouseEvent) {
    // First, because closing the menu takes the button out of its pane.
    void app.openPanel({ kind: 'extension', extension: p.extension, panel: p.id }, e);
    open = false;
  }

  async function trash() {
    open = false;
    await trashChat(chat.id, chat.rev, chat.title);
  }
</script>

{#if personas.length > 0}
  <label class="persona" title={t('chat.persona.hint')}>
    <span class="muted">{t('chat.persona.as')}</span>
    <Select
      value={chosen === null ? '' : String(chosen)}
      label={t('chat.persona.label')}
      options={[
        { value: '', label: current && chosen === null ? t('chat.persona.defaultNamed', { name: current.name }) : t('chat.persona.default') },
        ...personas.map((p) => ({ value: String(p.id), label: p.name }))
      ]}
      onchange={setPersona}
    />
  </label>
{/if}
{#if tweaks}
  <button class="tweak" onclick={() => (showTweaks = true)} title={t('chat.menu.tweaksHint')}>{t('chat.menu.tweaks', { count: tweaks })}</button>
{/if}
<div class="wrap">
  <button class="icon" aria-label={menuLabel} title={attention || memories ? menuLabel : undefined} aria-haspopup="menu" aria-expanded={open} onclick={toggle}><Icon name="more" />{#if attention || memories}<span class="dot corner" data-testid="summary-dot"></span>{/if}</button>
  {#if open}
    <div class="menu" role="menu" {@attach closable(() => (open = false))}>
      <button role="menuitem" onclick={() => ((open = false), search.open({ kind: 'chat', id: chat.id, title: app.chatTitle(chat.id) }))}>{t('chat.menu.search')}</button>
      <button role="menuitem" onclick={rename}>{t('chat.menu.rename')}</button>
      <button role="menuitem" onclick={duplicate}>{t('chat.menu.copy')}</button>
      <button role="menuitem" class="danger" onclick={trash}>{t('chat.menu.trash')}</button>
      <button role="menuitem" class="with-icon" onclick={() => ((open = false), void chat.summary.show())}><Icon name="summary" size={16} />{t('summary.menu')}{#if attention}<span class="attention"><span class="dot"></span>{attention === 'draft' ? t('summary.attention.draft') : t('summary.attention.failed')}</span>{/if}</button>
      <button role="menuitem" class="with-icon" onclick={() => ((open = false), void chat.memories.show())}><Icon name="lore" size={16} />{t('memory.menu')}{#if memories}<span class="attention"><span class="dot"></span>{memories === 'draft' ? t('memory.attention.draft') : t('memory.attention.failed')}</span>{/if}</button>
      <button role="menuitem" class="with-icon" onclick={() => ((open = false), (chat.trackers.open = true))}><Icon name="tracker" size={16} /><span>{t('trackers.menu')}<span class="about">{trackersOn ? t('trackers.menuOn', { count: trackersOn }) : t('trackers.menuOff')}</span></span>{#if chat.trackers.failed}<span class="attention"><span class="dot"></span>{t('trackers.menuFailed')}</span>{/if}</button>
      <button role="menuitem" onclick={() => ((open = false), (showTree = true))}>{t('chat.branches.menu')}</button>
      <button role="menuitem" onclick={() => ((open = false), (showTweaks = true))}>{t('chat.menu.tryInTab')}</button>
      <button role="menuitem" onclick={() => ((open = false), (showBooks = true))}>{t('lorebooks.menu')}</button>
      {#each registry.panels as p (`${p.extension}/${p.id}`)}
        <button role="menuitem" class="with-icon" title={t('extensions.from', { name: p.by })} onclick={(e) => openPanel(p, e)}><Icon name="extension" size={16} />{p.title}</button>
      {/each}
      {#if app.stEnabled}<a role="menuitem" href="/api/chats/{chat.id}/export?format=st-jsonl" download onclick={() => (open = false)} title={t('terms.swipe.exportHint')}>{t('chat.menu.exportSt')}</a>{/if}
      <a role="menuitem" href="/api/chats/{chat.id}/export?format=json" download onclick={() => (open = false)}>{t('chat.menu.exportJson')}</a>
    </div>
  {/if}
</div>

{#if showTree}<BranchTree {chat} onclose={() => (showTree = false)} />{/if}
{#if showTweaks}<TabTweaks {chat} onclose={() => (showTweaks = false)} />{/if}
{#if chat.summary.open}<SummaryPanel {chat} />{/if}
{#if chat.memories.open}<MemoryPanel {chat} onclose={() => (chat.memories.open = false)} />{/if}
{#if showBooks}<ChatLorebooks {chat} onclose={() => (showBooks = false)} />{/if}

<style>
  .persona { display: flex; gap: 4px; align-items: center; font-size: var(--text-sm); }
  .persona :global(.select) { max-width: 140px; font-size: var(--text-sm); }
  .wrap { position: relative; }
  .tweak { font-size: var(--text-sm); padding: 2px 8px; border-radius: var(--radius-pill); border: 1px solid var(--accent); background: none; color: var(--accent); }
  .menu { position: absolute; right: 0; top: 100%; z-index: 10; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius-md); padding: 4px; display: grid; min-width: 150px; }
  .menu button, .menu a { text-align: left; color: inherit; text-decoration: none; font-size: var(--text-md); background: none; border: none; padding: 6px 8px; border-radius: var(--radius-xs); }
  .menu .with-icon { display: flex; align-items: center; gap: 6px; }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--accent); flex: none; }
  .dot.corner { position: absolute; top: 2px; right: 2px; pointer-events: none; }
  .attention { display: inline-flex; align-items: center; gap: 4px; margin-left: auto; padding-left: 8px; font-size: var(--text-sm); color: var(--muted); white-space: nowrap; }
  .about { display: block; width: 190px; font-size: var(--text-sm); color: var(--muted); }
  .menu .danger { color: var(--danger); }
  .menu button:hover, .menu a:hover { background: var(--bg-2); }
</style>
