<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Which engine draws the desktop window (#236). Shown only inside that
     window; `drawn` is the engine drawing it now. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import { t } from '../../lib/i18n/index.svelte';
  import type { WindowEngine } from '../../lib/settings/window';

  interface Choice {
    /** The saved choice; null when nobody chose. */
    engine: WindowEngine | null;
    rev: number;
    /** What this start read; the window uses `engine` from the next one. */
    started_with: WindowEngine | null;
    override: { engine: WindowEngine; source: 'flag' | 'variable' } | null;
    servo_installed: boolean;
  }

  let { drawn }: { drawn: WindowEngine } = $props();

  let choice = $state<Choice | null>(null);
  let error = $state('');
  let busy = $state(false);

  const OPTIONS = [
    ['servo', 'settings.window.servo'],
    ['system', 'settings.window.system'],
  ] as const;
  const OVERRIDE = { flag: 'settings.window.flag', variable: 'settings.window.variable' } as const;
  const orDefault = (e: WindowEngine | null, c: Choice): WindowEngine => e ?? (c.servo_installed ? 'servo' : 'system');
  const picked = $derived(choice && orDefault(choice.engine, choice));

  const note = $derived.by(() => {
    if (!choice || !picked) return '';
    const o = choice.override;
    if (o) return t(OVERRIDE[o.source], { engine: o.engine });
    if (picked === 'servo' && !choice.servo_installed) return t('settings.window.notInstalled');
    if (picked !== orDefault(choice.started_with, choice)) return t('settings.window.restart');
    return picked === 'servo' && drawn === 'system' ? t('settings.window.fellBack') : '';
  });

  async function load() {
    try {
      choice = await http.get<Choice>('/api/admin/window');
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  $effect(() => {
    void load();
  });

  async function pick(engine: WindowEngine) {
    if (!choice) return;
    busy = true;
    try {
      await http.post('/api/admin/window', { op_id: newOpId(), engine, base_rev: choice.rev });
      app.toast(t('settings.window.saved'));
    } catch (e) {
      app.toast(e instanceof ApiError && e.status === 409 ? t('settings.window.conflict') : errText(e), 'error');
    }
    // Dropped first, so a refused choice does not leave its radio ticked.
    choice = null;
    await load();
    busy = false;
  }
</script>

<section data-setting="window.engine">
  <h2>{t('settings.window.title')}</h2>
  <p class="muted">{t('settings.window.about')}</p>
  {#each OPTIONS as [o, label] (o)}
    <label class="opt"><input type="radio" name="window-engine" checked={picked === o} disabled={busy || !choice} onchange={() => pick(o)} /> {t(label)}</label>
  {/each}
  {#if error}
    <p class="error">{error} <button onclick={load}>{t('common.action.retry')}</button></p>
  {:else if note}
    <p class="small" role="status">{note}</p>
  {/if}
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  p { margin: 0; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
  .small { font-size: var(--text-sm); }
  .error { color: var(--danger); }
</style>
