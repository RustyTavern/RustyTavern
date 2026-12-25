<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The facts and relationships of characters in a memory book (MEM-08),
     grouped by kind, and the form for a new one. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import type { Memory, MemoryBook, MemoryKind } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { library } from '../../lib/library/library.svelte';
  import type { Messages } from '../../lib/memory/memory';
  import FactRow from './FactRow.svelte';
  import MemoryText from './MemoryText.svelte';

  interface Props {
    items: Memory[];
    book: MemoryBook;
    /** Whom a new one can be about. */
    people: { id: number; name: string }[];
    chat: number | null;
    messages: Messages | null;
    onreload: () => Promise<void>;
    onleave?: () => void;
  }
  let { items, book, people, chat, messages, onreload, onleave }: Props = $props();

  let adding = $state(false);
  let kind = $state<MemoryKind>('fact');
  let picked = $state('');
  const about = $derived(people.find((p) => String(p.id) === picked) ?? people[0]);
  const groups = $derived([
    { title: t('memory.facts.facts'), list: items.filter((m) => m.kind === 'fact') },
    { title: t('memory.facts.relationships'), list: items.filter((m) => m.kind === 'relationship') },
  ]);

  function nameOf(id: number | null): string {
    if (id === null) return t('memory.facts.ofNobody');
    return people.find((p) => p.id === id)?.name ?? library.byId(id)?.name ?? t('memory.place.otherCharacter');
  }
</script>

{#each groups as g (g.title)}
  {#if g.list.length}
    <h4>{g.title}</h4>
    <ul aria-label={g.title}>
      {#each g.list as m (m.id)}
        <FactRow item={m} character={nameOf(m.character_id)} movable={!book.scope.startsWith('character:')} {chat} {messages} {onreload} {onleave} />
      {/each}
    </ul>
  {/if}
{/each}
{#if adding && about}
  <div class="new">
    <div class="row">
      <span>{t('memory.facts.kind')}</span>
      <Select
        value={kind}
        label={t('memory.facts.kind')}
        options={[
          { value: 'fact', label: t('memory.facts.fact') },
          { value: 'relationship', label: t('memory.facts.relationship') },
        ]}
        onchange={(v) => (kind = v as MemoryKind)}
      />
      <span>{t('memory.facts.character')}</span>
      <Select value={String(about.id)} label={t('memory.facts.character')} disabled={people.length < 2} options={people.map((p) => ({ value: String(p.id), label: p.name }))} onchange={(v) => (picked = v)} />
    </div>
    <MemoryText memory={null} book={book.id} item={{ kind, character_id: about.id }} onsaved={() => ((adding = false), void onreload())} oncancel={() => (adding = false)} />
  </div>
{:else if people.length}
  <div class="row"><button aria-label={t('memory.facts.addTo', { name: book.name })} onclick={() => (adding = true)}>{t('memory.facts.add')}</button></div>
{/if}

<style>
  h4 { margin: 0; font-size: var(--text-sm); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  .new { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  .row { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 8px; font-size: var(--text-md); }
</style>
