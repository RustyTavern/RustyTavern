<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How the model writes a memory of selected messages (MEM-02), for all chats. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import Select from '../ui/Select.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { Connection } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';

  /** What the server uses when none is set (rt-engine scene::DEFAULT_MAX_TOKENS). */
  const DEFAULT_MAX_TOKENS = 600;

  let connections = $state.raw<Connection[]>([]);
  const value = (key: string) => app.userSettings[key]?.value;
  const prompt = $derived(typeof value('memory_prompt') === 'string' ? (value('memory_prompt') as string) : '');
  const combinePrompt = $derived(typeof value('memory_combine_prompt') === 'string' ? (value('memory_combine_prompt') as string) : '');
  const maxTokens = $derived(typeof value('memory_max_tokens') === 'number' ? (value('memory_max_tokens') as number) : null);
  const connection = $derived(typeof value('memory_connection') === 'number' ? String(value('memory_connection')) : '');

  onMount(async () => {
    try {
      connections = await http.get<Connection[]>('/api/connections');
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  });
</script>

<details>
  <summary>{t('memory.scene.title')}</summary>
  <p class="muted">{t('memory.scene.about')}</p>
  <label class="field" data-setting="memory_prompt">
    <span>{t('memory.scene.prompt')}</span>
    <textarea rows="4" value={prompt} onchange={(e) => app.setUserSetting('memory_prompt', e.currentTarget.value.trim() ? e.currentTarget.value : null)}></textarea>
  </label>
  <p class="muted">{t('memory.scene.promptHint')}</p>
  <label class="field" data-setting="memory_combine_prompt">
    <span>{t('memory.scene.combinePrompt')}</span>
    <textarea rows="4" value={combinePrompt} onchange={(e) => app.setUserSetting('memory_combine_prompt', e.currentTarget.value.trim() ? e.currentTarget.value : null)}></textarea>
  </label>
  <p class="muted">{t('memory.scene.combinePromptHint')}</p>
  <div class="field" data-setting="memory_connection">
    <span aria-hidden="true">{t('memory.scene.connection')}</span>
    <Select
      value={connection}
      label={t('memory.scene.connection')}
      options={[{ value: '', label: t('memory.scene.sameConnection') }, ...connections.map((c) => ({ value: String(c.id), label: c.name }))]}
      onchange={(v) => app.setUserSetting('memory_connection', v === '' ? null : Number(v))}
    />
  </div>
  <label class="field" data-setting="memory_max_tokens">
    <span>{t('memory.scene.maxTokens')}</span>
    <input type="number" min="1" max="100000" value={maxTokens ?? ''} onchange={(e) => app.setUserSetting('memory_max_tokens', Math.max(0, Math.floor(Number(e.currentTarget.value) || 0)) || null)} />
  </label>
  <p class="muted">{t('memory.scene.maxTokensHint', { count: DEFAULT_MAX_TOKENS })}</p>
</details>

<style>
  details[open] { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  summary { cursor: pointer; }
  p { margin: 0; }
  .field { display: grid; gap: 4px; margin-top: 6px; }
  input, textarea { width: 100%; box-sizing: border-box; }
  textarea { resize: vertical; }
</style>
