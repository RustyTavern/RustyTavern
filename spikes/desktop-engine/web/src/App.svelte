<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script>
  import Chat from './Chat.svelte';
  const params = new URLSearchParams(location.search);
  const TABS = Number(params.get('tabs') ?? 10);
  let opened = $state([0]);
  let active = $state(0);
  let streaming = $state(params.get('stream') === '1');
  let ready = $state(false);
  // Open every tab once (like a user with N chats open), then come back to the first.
  $effect(() => {
    if (params.get('all') !== '1' || ready) return;
    let i = 1;
    const t = setInterval(() => {
      if (i < TABS) { opened.push(i); active = i; i++; }
      else { active = 0; clearInterval(t); ready = true; document.title = 'spike ready'; }
    }, 300);
    return () => clearInterval(t);
  });
  function open(i) { if (!opened.includes(i)) opened.push(i); active = i; }
</script>
<div class="tabs">
  {#each Array(TABS) as _, i}<button class:on={i === active} onclick={() => open(i)}>Chat {i + 1}</button>{/each}
  <label><input type="checkbox" bind:checked={streaming}> stream</label>
  {#if ready}<span id="ready">ready</span>{/if}
</div>
{#each opened as i (i)}<Chat tab={i} active={i === active} {streaming} />{/each}
<div class="input"><textarea placeholder="Type a message"></textarea></div>
<style>
  :global(body) { margin: 0; background: #14161c; color: #ddd; font-family: system-ui, sans-serif; }
  .tabs { position: fixed; top: 0; left: 0; right: 0; height: 40px; display: flex; gap: 4px; align-items: center; padding: 0 8px; background: #0e1016; }
  button { background: #222; color: #ccc; border: 0; padding: 6px 10px; border-radius: 6px; }
  button.on { background: #3a4a7a; color: #fff; }
  .input { position: fixed; bottom: 0; left: 0; right: 0; height: 56px; background: #0e1016; padding: 6px; box-sizing: border-box; }
  textarea { width: 100%; height: 100%; background: #1b1e27; color: #ddd; border: 1px solid #333; border-radius: 6px; }
</style>
