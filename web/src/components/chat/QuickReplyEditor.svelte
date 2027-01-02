<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Add, change, order and import quick-reply buttons (UI-07). Each button
     is saved by itself, so editing one never overwrites another that was
     changed in a different tab. -->
<script lang="ts">
  import { tabKeys } from '../../lib/ui/arrowKeys';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { QuickReply } from '../../lib/api/types';
  import { checkQuickReply } from '../../lib/chat/commands';
  import type { Button, Level } from '../../lib/chat/quickReplies';
  import type { ChatQuickReplies } from '../../lib/chat/quickReplies.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { modal } from '../../lib/ui/modal.svelte';

  let { replies, onclose }: { replies: ChatQuickReplies; onclose: () => void } = $props();

  let level = $state<Level>('global');
  const levels = $derived(replies.levels);
  const info = $derived(levels.find((l) => l.level === level) ?? levels[0]!);
  const buttons = $derived(replies.of(info.level));
  let busy = $state(false);

  /** The button in the form: a key when changing one, `new` when adding. */
  let editing = $state<string | null>(null);
  let label = $state('');
  let text = $state('');
  let send = $state(true);
  const check = $derived(checkQuickReply(text));
  const isCommand = $derived(text.trimStart().startsWith('/'));

  function open(b: Button | null) {
    editing = b ? b.key : 'new';
    label = b?.reply.label ?? '';
    text = b?.reply.text ?? '';
    send = b?.reply.send ?? true;
  }

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    try {
      await fn();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function saveForm() {
    const body = text.trim();
    if (!body) return;
    const l = label.trim() || body.split('\n', 1)[0]!.slice(0, 40);
    const key = editing;
    void run(async () => {
      const cur = buttons.find((b) => b.key === key);
      const ok = cur
        ? await replies.save(info.level, cur.key, { ...cur.reply, label: l, text: body, send })
        : await replies.add(info.level, { label: l, text: body, send });
      if (ok) editing = null;
    });
  }

  function remove(b: Button) {
    void run(async () => {
      if (!(await replies.save(b.level, b.key, null))) return;
      const kept: QuickReply = { ...b.reply };
      app.toast(t('chat.quickReplies.deleted', { label: b.reply.label }), 'info', {
        label: t('common.action.undo'),
        run: () => void replies.save(b.level, b.key, kept),
      });
    });
  }

  function importFile(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    void run(async () => {
      let set: unknown;
      try {
        set = JSON.parse(await file.text());
      } catch {
        throw new Error(t('chat.quickReplies.notJson', { file: file.name }));
      }
      const r = await replies.importSet(info.level, set, file.name.replace(/\.json$/i, ''));
      const parts = [t('chat.quickReplies.imported', { count: r.imported, name: r.name })];
      if (r.unchanged) parts.push(t('chat.quickReplies.unchanged', { count: r.unchanged }));
      if (r.skipped.length) parts.push(t('chat.quickReplies.skipped', { list: r.skipped.join('; ') }));
      app.toast(parts.join(' '), 'info');
    });
  }
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="qr-title">
  <div class="dialog">
    <header>
      <h2 id="qr-title">{t('chat.quickReplies.title')}</h2>
      <button class="icon" aria-label={t('common.action.close')} onclick={onclose}>✕</button>
    </header>
    <p class="muted small">{t('chat.quickReplies.intro')}</p>

    <div class="levels" role="tablist" {@attach tabKeys()} aria-label={t('chat.quickReplies.levels')}>
      {#each levels as l (l.level)}
        <button role="tab" aria-selected={l.level === info.level} tabindex={l.level === info.level ? 0 : -1} class={{ on: l.level === info.level }} onclick={() => ((level = l.level), (editing = null))}>
          {l.title} <span class="muted">{replies.of(l.level).length}</span>
        </button>
      {/each}
    </div>

    {#if buttons.length === 0}
      <p class="muted small">{t('chat.quickReplies.empty')}</p>
    {/if}
    <ul>
      {#each buttons as b, i (b.key)}
        <li>
          <div class="top">
            <b class={{ hidden: b.reply.hidden || !b.state.runnable }}>{b.reply.label}</b>
            {#if !b.state.runnable}<span class="tag" title={b.state.reason}>{t('chat.quickReplies.notOnRow')}</span>
            {:else if b.state.command}<span class="tag">{t('chat.quickReplies.command')}</span>
            {:else if !b.reply.send}<span class="tag">{t('chat.quickReplies.putsText')}</span>{/if}
            {#if b.reply.origin === 'st'}<span class="tag" title={b.reply.set ? t('chat.quickReplies.fromStSet', { set: b.reply.set }) : t('chat.quickReplies.fromSt')}>{t('chat.quickReplies.stTag')}</span>{/if}
            {#if b.reply.hidden}<span class="tag">{t('chat.quickReplies.hidden')}</span>{/if}
            <span class="spacer"></span>
            <button class="icon" aria-label={t('chat.quickReplies.moveUp', { label: b.reply.label })} disabled={busy || i === 0} onclick={() => run(() => replies.move(b, -1))}>↑</button>
            <button class="icon" aria-label={t('chat.quickReplies.moveDown', { label: b.reply.label })} disabled={busy || i === buttons.length - 1} onclick={() => run(() => replies.move(b, 1))}>↓</button>
          </div>
          <pre>{b.reply.text}</pre>
          <div class="acts">
            <button disabled={busy} onclick={() => open(b)}>{t('common.action.edit')}</button>
            <!-- Show and Hide do nothing for an entry the row never offers. -->
            {#if b.state.runnable}<button disabled={busy} onclick={() => run(() => replies.save(b.level, b.key, { ...b.reply, hidden: !b.reply.hidden }))}>{b.reply.hidden ? t('chat.quickReplies.show') : t('chat.quickReplies.hide')}</button>{/if}
            <button class="danger" disabled={busy} onclick={() => remove(b)}>{t('common.action.delete')}</button>
          </div>
        </li>
      {/each}
    </ul>

    {#if editing !== null}
      <form onsubmit={(e) => (e.preventDefault(), saveForm())}>
        <h3>{editing === 'new' ? t('chat.quickReplies.newTitle', { level: info.title }) : t('chat.quickReplies.editTitle')}</h3>
        <label>{t('chat.quickReplies.label')} <input bind:value={label} maxlength="60" placeholder={t('chat.quickReplies.labelPlaceholder')} /></label>
        <label>{t('chat.quickReplies.text')}
          <ExpandBox label={t('chat.quickReplies.text')}><textarea bind:value={text} rows="3" placeholder={t('chat.quickReplies.textPlaceholder')}></textarea></ExpandBox>
        </label>
        {#if text.trim() && !check.runnable}<p class="small warn" role="status">{check.reason}</p>{/if}
        {#if !isCommand}
          <label class="check"><input type="checkbox" bind:checked={send} /> {t('chat.quickReplies.sendNow')}</label>
        {/if}
        <div class="acts">
          <button type="button" onclick={() => (editing = null)}>{t('common.action.cancel')}</button>
          <button class="primary" disabled={busy || !text.trim()}>{t('common.action.save')}</button>
        </div>
      </form>
    {:else}
      <div class="acts">
        <button class="primary" disabled={busy} onclick={() => open(null)}>{t('chat.quickReplies.add')}</button>
        {#if app.stEnabled}
          <label class="file">
            <input type="file" accept=".json,application/json" disabled={busy} onchange={importFile} />
            <span>{t('chat.quickReplies.importSet')}</span>
          </label>
        {/if}
      </div>
      {#if app.stEnabled}<p class="muted small">{t('chat.quickReplies.importTo', { level: info.title })}</p>{/if}
    {/if}
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(560px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; align-content: start; }
  header { display: flex; align-items: center; }
  header h2 { margin: 0; font-size: var(--text-2xl); flex: 1; }
  h3 { margin: 0; font-size: var(--text-lg); }
  .levels { display: flex; gap: 6px; flex-wrap: wrap; }
  .levels button { border-radius: var(--radius-lg); min-height: 36px; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .levels button.on { border-color: var(--accent-2); background: var(--bg-2); }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; }
  li { background: var(--bg-2); border-radius: var(--radius-md); padding: 8px 10px; display: grid; gap: 6px; min-width: 0; }
  .top, .acts { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .top b { overflow-wrap: anywhere; }
  .top b.hidden { opacity: 0.6; }
  .spacer { flex: 1; }
  pre { margin: 0; font: inherit; font-size: var(--text-md); white-space: pre-wrap; overflow-wrap: anywhere; max-height: 6.5em; overflow-y: auto; color: var(--muted); }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--bg); white-space: nowrap; }
  .warn { color: var(--quote); }
  .small { font-size: var(--text-sm); margin: 0; }
  form { display: grid; gap: 8px; background: var(--bg-2); border-radius: var(--radius-md); padding: 10px; }
  form label { display: grid; gap: 4px; font-size: var(--text-md); }
  form label.check { display: flex; gap: 6px; align-items: center; }
  input:not([type]), textarea { width: 100%; }
  textarea { resize: vertical; }
  .acts { justify-content: flex-end; }
  .file { position: relative; display: inline-flex; }
  .file input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .file span { border: 1px solid var(--border); border-radius: var(--radius); padding: 6px 12px; min-height: 36px; display: inline-flex; align-items: center; }
  .file:focus-within span { border-color: var(--accent-2); }
</style>
