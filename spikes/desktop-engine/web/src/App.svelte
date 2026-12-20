<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script>
  import { tick } from 'svelte';
  import Chat from './Chat.svelte';
  const params = new URLSearchParams(location.search);
  const TABS = Number(params.get('tabs') ?? 10);
  const COUNT = Number(params.get('msgs') ?? 3000);
  const STREAMS = Number(params.get('streams') ?? (params.get('stream') === '1' ? 1 : 0));
  const RUN = params.get('run');
  let opened = $state([0]);
  let active = $state(0);
  let streamOn = $state(false);
  let ready = $state(false);
  const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const pct = (a, p) => { const s = [...a].sort((x, y) => x - y); return s.length ? +s[Math.min(s.length - 1, Math.floor(p * s.length))].toFixed(1) : null; };
  async function framesFor(ms) {
    const gaps = []; let last = performance.now(); const end = last + ms;
    while (performance.now() < end) { await new Promise((r) => requestAnimationFrame(r)); const n = performance.now(); gaps.push(n - last); last = n; }
    return { frames: gaps.length, p50: pct(gaps, 0.5), p95: pct(gaps, 0.95), max: pct(gaps, 1), over50: gaps.filter((g) => g > 50).length };
  }
  async function bench() {
    const r = { run: RUN, tabs: TABS, msgs: COUNT, streams: STREAMS, ua: navigator.userAgent };
    let t0 = performance.now();
    for (let i = 1; i < TABS; i++) { opened.push(i); active = i; await tick(); await frame(); }
    active = 0; await frame();
    r.open_all_ms = Math.round(performance.now() - t0);
    const sw = [];
    for (let k = 0; k < 30; k++) { const to = (k * 7 + 3) % TABS; t0 = performance.now(); active = to; await frame(); sw.push(performance.now() - t0); }
    r.switch_p50 = pct(sw, 0.5); r.switch_p95 = pct(sw, 0.95); r.switch_max = pct(sw, 1);
    r.idle = await framesFor(5000);
    streamOn = true; await sleep(500);
    r.streaming = await framesFor(20000);
    ready = true; document.title = 'spike ready';
    if (RUN) await fetch('/result', { method: 'POST', body: JSON.stringify(r) });
  }
  if (params.get('all') === '1') bench();
  function open(i) { if (!opened.includes(i)) opened.push(i); active = i; }
</script>
<div class="tabs">
  {#each Array(Math.min(TABS, 12)) as _, i}<button class:on={i === active} onclick={() => open(i)}>Chat {i + 1}</button>{/each}
  {#if TABS > 12}<span>+{TABS - 12} more (tab {active + 1} open)</span>{/if}
  {#if ready}<span id="ready">ready</span>{/if}
</div>
{#each opened as i (i)}<Chat tab={i} active={i === active} streaming={streamOn && i < STREAMS} count={COUNT} />{/each}
<div class="input"><textarea placeholder="Type a message"></textarea></div>
<style>
  :global(body) { margin: 0; background: #14161c; color: #ddd; font-family: system-ui, sans-serif; }
  .tabs { position: fixed; top: 0; left: 0; right: 0; height: 40px; display: flex; gap: 4px; align-items: center; padding: 0 8px; background: #0e1016; overflow: hidden; }
  button { background: #222; color: #ccc; border: 0; padding: 6px 10px; border-radius: 6px; }
  button.on { background: #3a4a7a; color: #fff; }
  .input { position: fixed; bottom: 0; left: 0; right: 0; height: 56px; background: #0e1016; padding: 6px; box-sizing: border-box; }
  textarea { width: 100%; height: 100%; background: #1b1e27; color: #ddd; border: 1px solid #333; border-radius: 6px; }
</style>
