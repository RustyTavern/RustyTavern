<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import RangeField from '../ui/RangeField.svelte';

  const FONT_KEY = 'rt.chat_font_size';
  let fontSize = $state(Number(localStorage.getItem(FONT_KEY)) || 15);

  function applyFont(v: number) {
    localStorage.setItem(FONT_KEY, String(v));
    document.documentElement.style.setProperty('--chat-font-size', `${v}px`);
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
    <h2>Connections</h2>
    <p class="muted">The KoboldCpp or Ollama servers that write replies.</p>
    <div class="row">
      <button onclick={() => app.open({ kind: 'connections' })}>Connections…</button>
      <button onclick={() => app.open({ kind: 'endpoints' })}>Approved addresses…</button>
    </div>
  </section>

  <section>
    <h2>Writing replies</h2>
    <p class="muted">Samplers, reply length and presets; how prompts are laid out; World Info; who you are in chats.</p>
    <div class="row">
      <button onclick={() => app.open({ kind: 'generation' })}>Generation and presets…</button>
      <button onclick={() => app.open({ kind: 'prompt_format' })}>Prompt format and variables…</button>
      <button onclick={() => app.open({ kind: 'world_info' })}>World Info…</button>
      <button onclick={() => app.open({ kind: 'personas' })}>Personas…</button>
    </div>
  </section>

  <section>
    <h2>Character library</h2>
    <label class="opt">
      <input type="checkbox" checked={app.userSettings['library.follow_latest']?.value === true} onchange={(e) => app.setUserSetting('library.follow_latest', e.currentTarget.checked)} />
      New chats follow the newest version of a card
    </label>
    <p class="muted">Off: a chat keeps the card as it was when the chat started, and shows when a newer version is available. Each character can override this in its editor.</p>
    <label class="opt">
      Check linked cards for updates every
      <input
        type="number"
        min="1"
        step="1"
        style="width: 64px"
        value={Number(app.userSettings['library.check_interval_days']?.value ?? 7) || 7}
        onchange={(e) => {
          const v = Math.round(Number(e.currentTarget.value));
          if (Number.isFinite(v) && v >= 1) void app.setUserSetting('library.check_interval_days', v);
        }}
      />
      days
    </label>
    <p class="muted">Covers cards from Chub, RisuRealm and plain links. Botbooru cards are never checked automatically; open one and press Check for updates. Each card can change its own interval or turn checks off.</p>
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
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
</style>
