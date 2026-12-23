<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How a group chat opens (GRP-05): everyone greets, one character does, or
     a greeting written for the group. Controlled: the parent keeps the value. -->
<script lang="ts">
  import type { GroupGreeting } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import Select from '../ui/Select.svelte';

  interface Props {
    value: GroupGreeting;
    members: { id: number; name: string }[];
    disabled?: boolean;
    onchange: (value: GroupGreeting) => void;
  }
  let { value, members, disabled = false, onchange }: Props = $props();

  const MODES = [
    { value: 'every', label: 'chat.greeting.every' },
    { value: 'member', label: 'chat.greeting.member' },
    { value: 'written', label: 'chat.greeting.written' },
  ] as const;
  const group = `greeting-${Math.random().toString(36).slice(2)}`;

  // Kept while another choice is looked at, so nothing typed is lost.
  let texts = $state<string[]>(['']);
  const shown = $derived(value.mode === 'written' ? value.texts : texts);

  function pick(mode: GroupGreeting['mode']) {
    if (value.mode === 'written') texts = value.texts;
    if (mode === 'every') onchange({ mode });
    else if (mode === 'written') onchange({ mode, texts });
    else if (members[0]) onchange({ mode, character_id: members[0].id });
  }

  function write(next: string[]) {
    texts = next;
    onchange({ mode: 'written', texts: next });
  }
</script>

<div class="greet">
  <div class="modes" role="radiogroup" aria-label={t('chat.greeting.title')}>
    {#each MODES as m (m.value)}
      <label><input type="radio" name={group} checked={value.mode === m.value} {disabled} onchange={() => pick(m.value)} /> {t(m.label)}</label>
    {/each}
  </div>
  {#if value.mode === 'member'}
    <Select value={String(value.character_id)} {disabled} label={t('chat.greeting.who')} testid="greeting-member"
      options={members.map((m) => ({ value: String(m.id), label: m.name }))}
      onchange={(v) => onchange({ mode: 'member', character_id: Number(v) })} />
  {:else if value.mode === 'written'}
    {#each shown as text, i (i)}
      <div class="text">
        <ExpandBox label={t('chat.greeting.text', { n: i + 1 })}><textarea rows="3" value={text} {disabled} aria-label={t('chat.greeting.text', { n: i + 1 })} oninput={(e) => write(shown.map((x, j) => (j === i ? e.currentTarget.value : x)))}></textarea></ExpandBox>
        {#if shown.length > 1}<button class="icon" {disabled} aria-label={t('chat.greeting.remove', { n: i + 1 })} onclick={() => write(shown.filter((_, j) => j !== i))}>✕</button>{/if}
      </div>
    {/each}
    <button class="add" {disabled} onclick={() => write([...shown, ''])}>{t('chat.greeting.add')}</button>
  {/if}
</div>

<style>
  .greet { display: grid; gap: 6px; justify-items: start; }
  .modes { display: flex; gap: 8px; flex-wrap: wrap; }
  .modes label { display: flex; gap: 4px; align-items: center; }
  .text { display: flex; gap: 6px; align-items: start; width: 100%; }
  .text > :global(.xb) { flex: 1; }
  textarea { width: 100%; resize: vertical; }
</style>
