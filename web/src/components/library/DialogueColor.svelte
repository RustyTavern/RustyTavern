<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The color of one character's spoken lines (UI-05), saved at once. -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { DIALOGUE_KEY, colorKey, dialogue } from '../../lib/theme/dialogue.svelte';
  import { pageColor } from '../../lib/theme/look.svelte';
  import MessageBody from '../chat/MessageBody.svelte';
  import Select from '../ui/Select.svelte';

  let { id }: { id: number } = $props();

  const choice = $derived(dialogue.choice(id));
  const own = $derived(choice !== 'avatar' && choice !== 'theme');
  $effect(() => dialogue.need(id));

  function pick(v: string) {
    if (v === 'own') v = dialogue.raw(id) ?? pageColor('quote');
    void app.setUserSetting(colorKey(id), v === 'avatar' ? null : v);
  }
</script>

<div class="field">
  <span>{t('library.editor.dialogue.label')}</span>
  {#if dialogue.on}
    <div class="row">
      <Select
        value={own ? 'own' : choice}
        label={t('library.editor.dialogue.label')}
        options={[
          { value: 'avatar', label: t('library.editor.dialogue.avatar') },
          { value: 'theme', label: t('library.editor.dialogue.theme') },
          { value: 'own', label: t('library.editor.dialogue.own') },
        ]}
        onchange={pick}
        testid="dialogue-color"
      />
      {#if own}
        <input type="color" aria-label={t('library.editor.dialogue.pick')} value={choice} onchange={(e) => pick(e.currentTarget.value)} />
      {/if}
      <div data-testid="dialogue-sample" style:--dialogue={dialogue.shown(id)}><MessageBody text={t('library.editor.dialogue.sample')} /></div>
    </div>
  {:else}
    <div class="row">
      <span class="muted">{t('library.editor.dialogue.off')}</span>
      <button onclick={() => app.setUserSetting(DIALOGUE_KEY, true)}>{t('library.editor.dialogue.turnOn')}</button>
    </div>
  {/if}
</div>

<style>
  .field { display: grid; gap: 4px; }
  .field > span { font-weight: 600; font-size: var(--text-md); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  input { width: 44px; height: 34px; padding: 2px; background: var(--bg-2); border: 1px solid var(--border); border-radius: var(--radius-md); cursor: pointer; }
</style>
