<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Draws an extension's view nodes. All text is plain text, and no style or
     address of the extension's is used. -->
<script lang="ts">
  import type { Node } from '../../lib/ext/validate';
  import Select from '../ui/Select.svelte';
  import PanelInput from './PanelInput.svelte';
  import Self from './PanelNodes.svelte';

  let { nodes, onpress }: { nodes: Node[]; onpress: (id: string, value?: unknown) => void } = $props();

  // An index is a fine key for what holds no state; a control keeps its own
  // id, so typing survives a render that moves it. Two with the same id fall
  // back to their place.
  const keyed = $derived.by(() => {
    const used = new Set<string>();
    return nodes.map((node, i) => {
      const id = 'id' in node ? `${node.type} ${node.id}` : '';
      const key = id && !used.has(id) ? id : `#${i}`;
      used.add(key);
      return { key, node };
    });
  });
</script>

{#each keyed as { key, node } (key)}
  {#if node.type === 'heading'}
    <h2>{node.text}</h2>
  {:else if node.type === 'text'}
    <p class={{ muted: node.tone === 'muted', error: node.tone === 'error' }}>{node.text}</p>
  {:else if node.type === 'badge'}
    <span class={['badge', node.tone]}>{node.text}</span>
  {:else if node.type === 'section'}
    <section>
      {#if node.title}<h2>{node.title}</h2>{/if}
      <Self nodes={node.children} {onpress} />
    </section>
  {:else if node.type === 'row'}
    <div class="row"><Self nodes={node.children} {onpress} /></div>
  {:else if node.type === 'list'}
    <ul>
      {#each node.items as item, i (i)}
        <li>
          <b>{item.title}</b>
          {#if item.text}<p class="muted">{item.text}</p>{/if}
          {#if item.children}<div class="row"><Self nodes={item.children} {onpress} /></div>{/if}
        </li>
      {/each}
    </ul>
  {:else if node.type === 'button'}
    <button class={node.tone} disabled={node.disabled} onclick={() => onpress(node.id)}>{node.label}</button>
  {:else if node.type === 'toggle'}
    <label class="toggle">
      <input
        type="checkbox"
        checked={node.value}
        disabled={node.disabled}
        onchange={(e) => {
          const on = e.currentTarget.checked;
          // The extension decides: the box shows its next render, not the click.
          e.currentTarget.checked = node.value;
          onpress(node.id, on);
        }}
      />
      {node.label}
    </label>
  {:else if node.type === 'slider' || node.type === 'input'}
    <PanelInput {node} onchange={(v) => onpress(node.id, v)} />
  {:else if node.type === 'select'}
    <div class="field">
      <span class="muted">{node.label}</span>
      <Select value={node.value} label={node.label} options={node.options} disabled={node.disabled} onchange={(v) => onpress(node.id, v)} />
    </div>
  {/if}
{/each}

<style>
  h2 { margin: 0; font-size: var(--text-base); overflow-wrap: anywhere; }
  p { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
  section { display: grid; gap: 8px; padding: 10px; border: 1px solid var(--border); border-radius: var(--radius); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; min-width: 0; }
  .row:empty { display: none; }
  /* Sections in a row stand side by side where there is room, to compare them. */
  .row > :global(section) { flex: 1 1 240px; min-width: 0; align-self: stretch; align-content: start; }
  .row > :global(.field) { flex: 1 1 100%; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; }
  li { display: grid; gap: 4px; overflow-wrap: anywhere; }
  .badge { font-size: var(--text-sm); padding: 1px 8px; border: 1px solid var(--border); border-radius: var(--radius-pill); justify-self: start; }
  .badge.warn { border-color: var(--accent); }
  .badge.error { color: var(--danger); border-color: var(--danger); }
  button { justify-self: start; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
  .danger { color: var(--danger); }
  .toggle { display: flex; gap: 8px; align-items: center; min-height: 32px; }
  .field { display: grid; gap: 4px; justify-items: start; font-size: var(--text-md); }
</style>
