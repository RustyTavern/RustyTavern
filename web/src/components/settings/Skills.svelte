<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Skills (EXT-04): folders of instructions a model can load. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { AddedSkill, AddSkill, Skill, TrashTarget, UpdateSkill } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { readSkill } from '../../lib/mcp';

  let skills = $state<Skill[]>([]);
  let error = $state('');
  let busy = $state(false);
  let folder: HTMLInputElement | undefined = $state();
  let single: HTMLInputElement | undefined = $state();

  async function load() {
    try {
      skills = await http.get<Skill[]>('/api/skills');
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  onMount(() => {
    void load();
    return app.onAnyEvent((e) => {
      const trashed = e.kind === 'trash' && (e.payload as { kind?: string }).kind === 'skill';
      if (e.kind === 'skill' || trashed) void load();
    });
  });

  async function act(work: () => Promise<unknown>) {
    try {
      await work();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
    await load();
  }

  async function add(input: HTMLInputElement) {
    const chosen = [...(input.files ?? [])];
    // The same folder can be chosen again after a change.
    input.value = '';
    if (!chosen.length) return;
    busy = true;
    await act(async () => {
      const read = await readSkill(chosen);
      if (!read) {
        app.toast(t('settings.skills.tooLarge'), 'error');
        return;
      }
      const body: AddSkill = { op_id: newOpId(), files: read.files };
      const { skill, replaced } = await http.post<AddedSkill>('/api/skills', body);
      app.toast(t(replaced ? 'settings.skills.replaced' : 'settings.skills.added', { name: skill.name }));
      if (read.skipped) app.toast(t('settings.skills.skipped', { count: read.skipped }), 'info');
    });
    busy = false;
  }

  const setEnabled = (s: Skill, enabled: boolean) =>
    act(() => http.post(`/api/skills/${s.id}/update`, { op_id: newOpId(), base_rev: s.rev, enabled } satisfies UpdateSkill));

  const remove = (s: Skill) =>
    act(async () => {
      const body: TrashTarget = { op_id: newOpId(), kind: 'skill', id: s.id, base_rev: s.rev };
      await http.post('/api/trash/delete', body);
      app.toast(t('settings.skills.removed', { name: s.name }));
    });
</script>

<section data-setting="skills">
  <h2>{t('settings.skills.title')}</h2>
  <p class="muted">{t('settings.skills.intro')}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <ul>
    {#each skills as s (s.id)}
      <li>
        <div class="head">
          <label class="name">
            <input type="checkbox" checked={s.enabled} aria-label={t('settings.skills.on', { name: s.name })} onchange={(e) => void setEnabled(s, e.currentTarget.checked)} />
            <b>{s.name}</b>
          </label>
          <span class="muted small" title={s.files.join('\n')}>{t('settings.skills.files', { count: s.files.length })}</span>
        </div>
        <span class="muted">{s.description}</span>
        <div><button class="danger" onclick={() => void remove(s)}>{t('common.action.delete')}</button></div>
      </li>
    {:else}
      <li class="muted">{t('settings.skills.empty')}</li>
    {/each}
  </ul>
  <div class="row">
    <button class="primary" disabled={busy} onclick={() => folder?.click()}>{t('settings.skills.addFolder')}</button>
    <button disabled={busy} onclick={() => single?.click()}>{t('settings.skills.addFile')}</button>
  </div>
  <input bind:this={folder} type="file" webkitdirectory multiple hidden data-testid="skill-folder" onchange={(e) => void add(e.currentTarget)} />
  <input bind:this={single} type="file" accept=".md" hidden data-testid="skill-file" onchange={(e) => void add(e.currentTarget)} />
</section>

<style>
  section { display: grid; gap: 12px; }
  h2 { margin: 12px 0 0; font-size: var(--text-2xl); }
  p { margin: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  li { display: grid; gap: 6px; background: var(--panel); border-radius: var(--radius-md); padding: 10px; min-width: 0; overflow-wrap: anywhere; }
  .head { display: flex; gap: 8px; align-items: center; justify-content: space-between; }
  .name { display: flex; gap: 8px; align-items: center; min-width: 0; }
  .small { font-size: var(--text-sm); white-space: nowrap; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
