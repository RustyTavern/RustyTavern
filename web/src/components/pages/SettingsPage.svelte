<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import { demoMode } from '../../lib/chat/generation';
  import RangeField from '../ui/RangeField.svelte';

  const FONT_KEY = 'rt.chat_font_size';
  let fontSize = $state(Number(localStorage.getItem(FONT_KEY)) || 15);
  let demo = $state(demoMode());

  function applyFont(v: number) {
    localStorage.setItem(FONT_KEY, String(v));
    document.documentElement.style.setProperty('--chat-font-size', `${v}px`);
  }

  function setDemo(on: boolean) {
    demo = on;
    if (on) localStorage.setItem('rt.demo', '1');
    else localStorage.removeItem('rt.demo');
  }
</script>

<div class="settings">
  <h1>Settings</h1>

  <section>
    <h2>Tabs</h2>
    <p class="muted">In-app tabs keep every chat in one page and use the least memory. Browser tabs open each chat in its own browser tab. The desktop window always uses in-app tabs.</p>
    <label class="opt"><input type="radio" name="tabmode" checked={app.tabMode === 'in_app'} onchange={() => app.setUserSetting('ui.tab_mode', 'in_app')} /> In-app tabs</label>
    <label class="opt"><input type="radio" name="tabmode" checked={app.tabMode === 'browser'} onchange={() => app.setUserSetting('ui.tab_mode', 'browser')} /> Browser tabs</label>
  </section>

  <section>
    <h2>Display on this device</h2>
    <RangeField label="Chat text size" bind:value={fontSize} min={11} max={24} step={1} unit="px" onchange={applyFont} />
  </section>

  <section>
    <h2>Developer</h2>
    <label class="opt"><input type="checkbox" checked={demo} onchange={(e) => setDemo(e.currentTarget.checked)} /> Demo replies (a canned reply streams locally, nothing is saved)</label>
  </section>

  <section>
    <h2>Connections</h2>
    <button onclick={() => app.open({ kind: 'endpoints' })}>Approved addresses…</button>
  </section>

  <section>
    <h2>Account</h2>
    <p>Signed in as <b>{app.me?.handle}</b>{app.me?.admin ? ' (administrator)' : ''}.</p>
    <button onclick={() => app.logout()}>Log out</button>
  </section>
</div>

<style>
  .settings { padding: 16px; max-width: 640px; display: grid; gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  section { display: grid; gap: 6px; }
  p { margin: 0; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
</style>
