<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import JsonlSection from './JsonlSection.svelte';
  import SnapshotsSection from './SnapshotsSection.svelte';
  import { app } from '../../lib/app.svelte';
  import { unread } from '../../lib/chat/unread.svelte';
  import RangeField from '../ui/RangeField.svelte';

  const FONT_KEY = 'rt.chat_font_size';
  let fontSize = $state(Number(localStorage.getItem(FONT_KEY)) || 15);

  function applyFont(v: number) {
    localStorage.setItem(FONT_KEY, String(v));
    document.documentElement.style.setProperty('--chat-font-size', `${v}px`);
  }

  let notifyNote = $state('');
  async function toggleNotify(on: boolean) {
    const now = await unread.setNotify(on);
    notifyNote = on && !now ? 'The browser did not allow notifications. Allow them for this site in the browser settings, then turn this on again.' : '';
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
    <h2>New replies</h2>
    <p class="muted">A reply that finishes in a chat you are not looking at gets a dot in the chat list and on its tab until you open it, and a note at the bottom of the screen.</p>
    {#if unread.notifySupported}
      <label class="opt">
        <input type="checkbox" checked={unread.notify} disabled={unread.notifyBlocked && !unread.notify} onchange={(e) => toggleNotify(e.currentTarget.checked)} />
        Also show a desktop notification while RustyTavern is in the background (this device)
      </label>
      {#if unread.notifyBlocked}<p class="muted small">Notifications are blocked for this site. Allow them in the browser settings to use this.</p>{/if}
      {#if notifyNote}<p class="error small">{notifyNote}</p>{/if}
    {/if}
  </section>

  <section>
    <h2>Keys and the back button</h2>
    <p class="muted">On a phone, back closes the open menu or dialog, then goes from a chat to the chat list, and only then leaves RustyTavern.</p>
    <dl class="keys">
      <dt><kbd>Esc</kbd></dt><dd>Close the open menu or dialog</dd>
      <dt><kbd>Enter</kbd> / <kbd>Shift</kbd>+<kbd>Enter</kbd></dt><dd>Send / new line (phones: the Send button sends)</dd>
      <dt><kbd>↑</kbd> in an empty message box</dt><dd>Edit your last message</dd>
      <dt><kbd>←</kbd> <kbd>→</kbd> in an empty message box</dt><dd>Previous or next swipe of the last reply; → past the last asks for a new one</dd>
      <dt><kbd>Alt</kbd>+<kbd>1</kbd>…<kbd>9</kbd></dt><dd>Go to tab 1 to 8; 9 is the last tab</dd>
      <dt><kbd>/</kbd></dt><dd>Search chats</dd>
      <dt><kbd>Ctrl</kbd>+<kbd>S</kbd> in the character editor</dt><dd>Save</dd>
    </dl>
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
    <h2>Search</h2>
    <label class="opt">
      <input type="checkbox" checked={app.userSettings['search.meaning']?.value === true} onchange={(e) => app.setUserSetting('search.meaning', e.currentTarget.checked)} />
      Search by meaning
    </label>
    <p class="muted">Finds messages about something even when they use other words. Turning it on downloads a model of about 130 MB once, then prepares your messages in the background, behind chat replies.</p>
    <div class="row"><button onclick={() => app.open({ kind: 'search' })}>Open search</button><span class="muted">It shows how far the preparing has got.</span></div>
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
    <div class="row"><button onclick={() => app.open({ kind: 'cleanup' })}>Clean up chats and characters…</button></div>
    <p class="muted">Find empty, tiny and copied chats and characters imported twice, and move them to the trash.</p>
  </section>

  <JsonlSection />

  <SnapshotsSection />

  {#if app.me?.admin}
    <section>
      <h2>Server</h2>
      <div class="row"><button onclick={() => app.open({ kind: 'admin' })}>Server administration…</button></div>
      <p class="muted">Accounts, storage, backups, background work and the image archive.</p>
    </section>
  {/if}

  <section>
    <h2>Account</h2>
    <p>Signed in as <b>{app.me?.handle}</b>{app.me?.admin ? ' (administrator)' : ''}.</p>
    <div class="row">
      <button onclick={() => app.open({ kind: 'devices' })}>Paired devices…</button>
      <button onclick={() => app.logout()}>Log out</button>
    </div>
    <p class="muted">Pair a phone by scanning a QR code, and unpair devices you no longer use. Logging out on a paired device unpairs it.</p>
  </section>
</div>

<style>
  .settings { padding: 16px; max-width: 640px; display: grid; gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  section { display: grid; gap: 6px; }
  p { margin: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .keys { display: grid; grid-template-columns: max-content 1fr; gap: 4px 12px; margin: 0; font-size: 13px; }
  .keys dd { margin: 0; color: var(--muted); }
  kbd { font: inherit; font-size: 12px; padding: 0 5px; border: 1px solid var(--border); border-radius: 4px; background: var(--bg-2); }
  .small { font-size: 12px; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
</style>
