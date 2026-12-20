<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The second step of adding a connection: what Check found, and one button
     to add it. A dialog because an inline panel was missed (#348). -->
<script lang="ts">
  import { BACKEND_NAMES, isOpenAiFamily } from '../../lib/api/backends';
  import type { BackendKind, Probed } from '../../lib/api/types';
  import { closable } from '../../lib/ui/back.svelte';
  import { trapFocus } from '../../lib/ui/focusTrap';
  import ModelPicker from '../ui/ModelPicker.svelte';

  interface Props {
    probed: Probed;
    model: string;
    name: string;
    busy: boolean;
    error: string;
    onadd: () => void;
    onclose: () => void;
    /** Check again as the other OpenAI-compatible API style. */
    onstyle: (kind: BackendKind) => void;
    /** Gets focus on close when the element focused before the dialog is gone. */
    returnFocus?: () => HTMLElement | null | undefined;
  }
  let { probed, model = $bindable(), name = $bindable(), busy, error, onadd, onclose, onstyle, returnFocus }: Props = $props();

  const caps = $derived(probed.caps);
</script>

<div class="modal" {@attach closable(onclose)} role="dialog" aria-modal="true" aria-labelledby="ac-title" aria-describedby="ac-next">
  <form
    class="dialog"
    {@attach trapFocus(returnFocus)}
    onsubmit={(e) => {
      e.preventDefault();
      onadd();
    }}
  >
    <h2 id="ac-title">Server found</h2>
    <dl>
      <dt>Type</dt>
      <dd>{BACKEND_NAMES[caps.kind] ?? caps.kind}</dd>
      {#if caps.model}
        <dt>Model</dt>
        <dd>{caps.model}</dd>
      {/if}
      {#if caps.context_length}
        <dt>Context</dt>
        <dd>{caps.context_length.toLocaleString()} tokens</dd>
      {/if}
      <dt>Address</dt>
      <dd><code>{probed.base_url}</code></dd>
    </dl>
    {#if !caps.can_stream}<p class="muted small">This server does not stream: replies appear when they are complete.</p>{/if}
    <p id="ac-next" class="next">It is not saved yet. Add it to use it for replies.</p>

    {#if isOpenAiFamily(caps.kind)}
      <label class="small check">
        <input type="checkbox" checked={caps.kind === 'openai_chat'} disabled={busy} onchange={(e) => onstyle(e.currentTarget.checked ? 'openai_chat' : 'openai')} />
        <span>Use chat completions. Most hosted models (OpenRouter, OpenAI) are made for chat; text completion gives full control of the prompt format.</span>
      </label>
    {/if}
    {#if caps.models?.length}
      {#if caps.models.length > 12}
        <ModelPicker models={caps.models} value={model} label="Model" onpick={(m) => (model = m)} />
      {:else if caps.models.length > 1}
        <label class="field">
          <span class="small muted">Model</span>
          <select bind:value={model}>
            {#each caps.models as m (m)}<option value={m}>{m}</option>{/each}
          </select>
        </label>
      {/if}
    {/if}
    <label class="field">
      <span class="small muted">Name (optional)</span>
      <input bind:value={name} placeholder={caps.model ?? BACKEND_NAMES[caps.kind] ?? ''} autocomplete="off" />
    </label>

    {#if error}<p class="error small" role="alert">{error}</p>{/if}
    <div class="row">
      <button type="button" onclick={onclose}>Cancel</button>
      <button type="submit" class="primary" data-autofocus disabled={busy}>{busy ? 'Adding…' : 'Add connection'}</button>
    </div>
  </form>
</div>

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 30; padding: 12px; padding-bottom: calc(12px + var(--kb, 0px)); }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); max-height: 100%; overflow-y: auto; display: grid; gap: 10px; margin: 0; box-sizing: border-box; }
  h2 { margin: 0; font-size: 18px; }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 4px 12px; margin: 0; }
  dt { color: var(--muted); font-size: 12px; align-self: center; }
  dd { margin: 0; min-width: 0; overflow-wrap: anywhere; }
  p { margin: 0; }
  .small { font-size: 12px; }
  .check { display: flex; gap: 6px; align-items: flex-start; }
  .field { display: grid; gap: 2px; }
  .field input, .field select { width: 100%; box-sizing: border-box; }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
</style>
