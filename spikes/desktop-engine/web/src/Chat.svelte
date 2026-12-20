<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script>
  import { untrack } from 'svelte';
  import { makeChat } from './data.js';
  let { tab, active, streaming } = $props();
  const ROW = 140, OVERSCAN = 6;
  let msgs = $state(makeChat(tab, 3000));
  let scrollTop = $state(1e9), height = $state(800), el;
  const first = $derived(Math.max(0, Math.floor(scrollTop / ROW) - OVERSCAN));
  const last = $derived(Math.min(msgs.length, Math.ceil((scrollTop + height) / ROW) + OVERSCAN));
  $effect(() => { if (el && active) { el.scrollTop = el.scrollHeight; } });
  $effect(() => {
    if (!active || !streaming) return;
    // untrack: reading msgs here must not make this effect depend on msgs.
    const idx = untrack(() => { msgs.push({ id: msgs.length, user: false, name: `Character ${tab + 1}`, text: '' }); return msgs.length - 1; });
    const t = setInterval(() => { msgs[idx].text += 'and the rain kept falling softly '; if (el) el.scrollTop = el.scrollHeight; }, 50);
    return () => clearInterval(t);
  });
  function md(t) { return t.replace(/\*([^*]+)\*/g, '<em>$1</em>').split('\n\n').map((p) => `<p>${p}</p>`).join(''); }
</script>
<div class="chat" bind:this={el} bind:clientHeight={height} onscroll={() => (scrollTop = el.scrollTop)} style:display={active ? 'block' : 'none'}>
  <div style:height="{msgs.length * ROW}px" style:position="relative">
    {#each msgs.slice(first, last) as m (m.id)}
      <div class="msg" class:user={m.user} style:top="{m.id * ROW}px">
        <div class="avatar">{m.name[0]}</div>
        <div class="body"><b>{m.name}</b>{@html md(m.text)}</div>
      </div>
    {/each}
  </div>
</div>
<style>
  .chat { position: absolute; inset: 40px 0 56px 0; overflow-y: auto; }
  .msg { position: absolute; left: 0; right: 0; height: 132px; overflow: hidden; display: flex; gap: 10px; padding: 4px 12px; border-bottom: 1px solid #333; }
  .msg.user { background: #1d2230; }
  .avatar { width: 40px; height: 40px; border-radius: 50%; background: #445; color: #fff; display: grid; place-items: center; flex: none; }
  .body { font-size: 14px; line-height: 1.4; }
  .body :global(p) { margin: 2px 0; }
</style>
