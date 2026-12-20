<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- "Try it in this tab" (SYS-17 tab scope): sampler values that only this
     browser tab sends with its replies. Nothing is saved unless the user
     keeps them for the chat, so tweaks in one tab never change another. -->
<script lang="ts">
  import { closable } from '../../lib/ui/back.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { tabOverrides } from '../../lib/settings/tabOverrides.svelte';

  let { chat, onclose }: { chat: ChatState; onclose: () => void } = $props();

  const FIELDS: { key: string; label: string; step: number }[] = [
    { key: 'temperature', label: 'Temperature', step: 0.01 },
    { key: 'min_p', label: 'Min P', step: 0.01 },
    { key: 'top_p', label: 'Top P', step: 0.01 },
    { key: 'top_k', label: 'Top K', step: 1 },
    { key: 'rep_pen', label: 'Repetition penalty', step: 0.01 },
    { key: 'dry_multiplier', label: 'DRY multiplier', step: 0.01 },
    { key: 'xtc_probability', label: 'XTC probability', step: 0.01 },
    { key: 'seed', label: 'Seed', step: 1 },
  ];

  const mine = $derived(tabOverrides.get(chat.id));
  const count = $derived(Object.keys(mine).length);

  /** What a reply uses without the tab value: the chat's, else the user's. */
  function inherited(key: string): string {
    const k = `sampler.${key}`;
    // `samplers` is the older one-object form, still honored by the server.
    const old = (s: Record<string, { value: unknown }>) => (s.samplers?.value as Record<string, unknown> | undefined)?.[key];
    const v = chat.settings[k]?.value ?? old(chat.settings) ?? app.userSettings[k]?.value ?? old(app.userSettings);
    return typeof v === 'number' ? String(v) : 'default';
  }

  function set(key: string, raw: string) {
    const v = raw.trim() === '' ? undefined : Number(raw);
    if (v !== undefined && !Number.isFinite(v)) return;
    tabOverrides.set(chat.id, `sampler.${key}`, v);
  }

  let saving = $state(false);
  async function keep() {
    saving = true;
    try {
      for (const [k, v] of Object.entries(mine)) await chat.setSetting(k, v);
      tabOverrides.clear(chat.id);
      app.toast('Saved for this chat. Every tab and device now uses these values here.');
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      saving = false;
    }
  }
</script>


<div class="modal" {@attach closable(onclose)} role="dialog" aria-modal="true" aria-labelledby="tt-title">
  <div class="dialog">
    <header>
      <h2 id="tt-title">Try in this tab</h2>
      <button class="icon" onclick={onclose} aria-label="Close">✕</button>
    </header>
    <p class="muted small">
      These values go only with replies asked for from this tab, until it is closed. Other tabs and devices keep their own. Leave a box empty to use the saved value.
    </p>
    <div class="grid">
      {#each FIELDS as f (f.key)}
        <label>
          <span>{f.label}</span>
          <input
            type="number"
            step={f.step}
            value={typeof mine[`sampler.${f.key}`] === 'number' ? String(mine[`sampler.${f.key}`]) : ''}
            placeholder={inherited(f.key)}
            onchange={(e) => set(f.key, e.currentTarget.value)}
          />
        </label>
      {/each}
    </div>
    <div class="row">
      <button disabled={!count} onclick={() => tabOverrides.clear(chat.id)}>Clear</button>
      <span class="grow"></span>
      <button disabled={!count || saving} onclick={keep} title="Save these values as this chat's settings">Keep for this chat</button>
    </div>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(480px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: 16px; flex: 1; }
  .small { font-size: 12px; margin: 0; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(180px, 1fr)); gap: 8px; }
  label { display: grid; gap: 2px; font-size: 13px; }
  .row { display: flex; gap: 8px; }
  .grow { flex: 1; }
</style>
