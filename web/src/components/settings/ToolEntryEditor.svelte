<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One tool entry of a preset (PRM-16): a tool the preset answers, state
     sent as the answer to a call, or a call every reply starts with. Saves
     when a field is left, like the other preset fields. -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import Select from '../ui/Select.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Tool } from '../../lib/api/types';
  import { t, tDynamic } from '../../lib/i18n/index.svelte';
  import { TOOL_TEXT, readObject, type ToolEntry } from '../../lib/settings/presets';

  interface Props {
    name: string;
    tool: ToolEntry;
    /** The user's tools, for a call. */
    tools: Tool[];
    /** Names of the tools this preset answers. */
    answered: string[];
    onname: (name: string) => void;
    onsave: (tool: ToolEntry) => void;
  }
  let { name, tool, tools, answered, onname, onsave }: Props = $props();

  const usable = $derived(answered.includes(tool.tool) || tools.some((x) => x.name === tool.tool && x.permission !== 'off'));
  const options = $derived([
    ...tools.filter((x) => x.permission !== 'off').map((x) => ({ value: x.name, label: x.label })),
    ...answered.filter((n) => !tools.some((x) => x.name === n && x.permission !== 'off')).map((n) => ({ value: n, label: n })),
    ...(usable ? [] : [{ value: tool.tool, label: t('settings.presets.tools.off', { name: tools.find((x) => x.name === tool.tool)?.label ?? tool.tool }) }]),
  ]);

  const resultLabel = $derived(tool.type === 'state' ? t('settings.presets.tools.state') : t('settings.presets.tools.result'));

  function patch(change: Partial<ToolEntry>) {
    onsave({ ...$state.snapshot(tool), ...change });
  }

  function json(v: Record<string, unknown> | undefined): string {
    return v && Object.keys(v).length ? JSON.stringify(v, null, 2) : '';
  }

  function setObject(key: 'parameters' | 'arguments', text: string) {
    const v = readObject(text);
    if (v) patch({ [key]: v });
    else app.toast(t('settings.presets.tools.notJson', { example: '{"place": "town"}' }), 'error');
  }
</script>

<p class="muted small"><strong>{tDynamic(TOOL_TEXT[tool.type].title)}</strong><br />{tDynamic(TOOL_TEXT[tool.type].about)}</p>
<label><span class="small">{t('settings.presets.tools.name')}</span><input value={name} onchange={(e) => onname(e.currentTarget.value)} /></label>
{#if tool.type === 'call'}
  <div class="field">
    <span class="small">{t('settings.presets.tools.tool')}</span>
    <Select value={tool.tool} {options} label={t('settings.presets.tools.tool')} onchange={(v) => patch({ tool: v })} />
  </div>
  {#if !usable}<p class="muted small">{t('settings.presets.tools.offAbout')}</p>{/if}
{:else}
  <label><span class="small">{t('settings.presets.tools.toolName')}</span><input class="mono" maxlength="64" value={tool.tool} onchange={(e) => patch({ tool: e.currentTarget.value.trim() })} /></label>
  <label><span class="small">{t('settings.presets.tools.description')}</span><textarea rows="2" value={tool.description ?? ''} onchange={(e) => patch({ description: e.currentTarget.value })}></textarea></label>
{/if}
{#if tool.type === 'declare'}
  <label><span class="small">{t('settings.presets.tools.parameters')}</span><textarea class="mono" rows="4" value={json(tool.parameters)} onchange={(e) => setObject('parameters', e.currentTarget.value)}></textarea></label>
{:else}
  <label><span class="small">{t('settings.presets.tools.arguments')}</span><textarea class="mono" rows="2" value={json(tool.arguments)} onchange={(e) => setObject('arguments', e.currentTarget.value)}></textarea></label>
{/if}
{#if tool.type !== 'call'}
  <label><span class="small">{resultLabel}</span><ExpandBox label={resultLabel}><textarea rows="4" value={tool.result ?? ''} onchange={(e) => patch({ result: e.currentTarget.value })}></textarea></ExpandBox></label>
{/if}

<style>
  p { margin: 0; }
  label, .field { display: grid; gap: 3px; }
  .small { font-size: var(--text-sm); }
  .mono { font-family: var(--mono); }
  textarea { width: 100%; box-sizing: border-box; font-family: inherit; }
  textarea.mono { font-family: var(--mono); }
</style>
