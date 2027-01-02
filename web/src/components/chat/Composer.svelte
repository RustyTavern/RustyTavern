<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { menu as menuKeys } from '../../lib/ui/arrowKeys';
  import { onMount } from 'svelte';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import { completion, findCommand, isCommand, suggest, type CommandSpec } from '../../lib/chat/commands';
  import { queue } from '../../lib/chat/generation.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import LiveTextarea from './LiveTextarea.svelte';
  import IconButton from '../ui/IconButton.svelte';
  import Icon from '../ui/Icon.svelte';
  import { checkImage, imageFiles, MAX_IMAGES, thumbUrl, uploadImage, IMAGE_TYPES } from '../../lib/chat/attachments';
  import { errText } from '../../lib/app.svelte';

  interface Props {
    chatId: number;
    draftKey: string;
    /** Sends the text and the hashes of the attached images. */
    onsend: (text: string, images: string[]) => void;
    /** Adds the message and asks for no reply. */
    onadd: (text: string, images: string[]) => void;
    ongenerate: (kind: 'new' | 'continue' | 'impersonate') => void;
    onstop: () => void;
    oninspect: () => void;
    /** Opens the bar for an instruction for the next reply. */
    onguide: () => void;
    /** Runs a slash command line. Resolves what to tell the user when it did not run, or null. */
    oncommand: (text: string) => Promise<string | null>;
    /** Opens the quick reply editor. */
    onquickreplies: () => void;
    /** A reply is queued or being written for this chat. */
    busy?: boolean;
    /** An arrow key in the empty box; true when the chat used it. */
    onarrow?: (key: 'up' | 'left' | 'right') => boolean;
    /** The connection that will reply, when its model cannot see images. */
    blindModel?: string | null;
  }
  let { chatId, draftKey, onsend, onadd, ongenerate, onstop, onguide, oninspect, oncommand, onquickreplies, busy = false, onarrow, blindModel = null }: Props = $props();

  let text = $state('');
  let restored = $state(false);
  let menu = $state(false);
  const coarse = typeof window !== 'undefined' && window.matchMedia('(pointer: coarse)').matches;

  onMount(async () => {
    const saved = await loadDraft(draftKey);
    // Text typed before the draft loaded wins over the stored copy.
    if (saved && !text) text = saved;
    restored = true;
  });

  // "Write my reply for me" lands here, on the device that asked, as text
  // to review before sending.
  onMount(() =>
    queue.onFinished((g) => {
      if (g.chat_id !== chatId || g.kind !== 'impersonate' || !g.output.trim()) return;
      // A fast model finishes before the `/impersonate` that asked for it is
      // answered: the command is still in the box and must not join the draft.
      const kept = running && isCommand(text) ? '' : text.trimEnd();
      text = kept.trim() ? `${kept} ${g.output.trim()}` : g.output.trim();
      saveDraft(draftKey, text);
    }),
  );

  // ---- slash commands (UI-07) ----------------------------------------------

  /** Why the last command did not run. The text stays in the box so it can be fixed. */
  let commandError = $state<string | null>(null);
  let running = $state(false);
  /** The list was closed with Esc for the text as it is now. */
  let dismissed = $state('');
  let picked = $state(0);
  const commands = $derived(dismissed === text ? null : suggest(text));
  const listed = $derived(commands !== null && commands.length > 0 ? commands : null);

  $effect(() => {
    void text;
    picked = 0;
  });

  function pick(c: CommandSpec) {
    text = completion(c);
    saveDraft(draftKey, text);
    commandError = null;
    box?.focus();
  }

  async function run(line: string) {
    if (running) return;
    running = true;
    commandError = null;
    try {
      const failed = await oncommand(line);
      if (failed) {
        commandError = failed;
      } else if (text.trim() === line) {
        text = '';
        clearDraft(draftKey);
      }
    } finally {
      running = false;
    }
  }

  /** Shows why a command from a quick reply did not run. */
  export function showError(message: string) {
    commandError = message;
  }

  /** Adds text to the box without sending it (a quick reply set to "put in the box"). */
  export function insert(more: string) {
    text = text.trim() ? `${text.trimEnd()} ${more}` : more;
    saveDraft(draftKey, text);
    box?.focus();
  }

  let box: LiveTextarea | undefined = $state();

  /** Puts the cursor in the message box (a tab that was just shown). */
  export function focusBox() {
    box?.focus();
  }

  // ---- image attachments (MED-01) ------------------------------------------

  /** Uploaded images waiting to go with the next message. */
  let images = $state<string[]>([]);
  let uploading = $state(0);
  let attachError = $state<string | null>(null);
  let picker: HTMLInputElement | undefined = $state();

  /** Uploads images picked, pasted or dropped. Other files are refused with a reason. */
  export async function addFiles(files: File[]) {
    attachError = null;
    for (const file of files) {
      const why = checkImage(file);
      if (why) {
        attachError = why;
        continue;
      }
      if (images.length + uploading >= MAX_IMAGES) {
        attachError = t('chat.attach.tooMany', { max: String(MAX_IMAGES) });
        break;
      }
      uploading++;
      try {
        const a = await uploadImage(file);
        if (!images.includes(a.hash)) images.push(a.hash);
      } catch (e) {
        attachError = errText(e);
      } finally {
        uploading--;
      }
    }
  }

  function pickedFiles(e: Event & { currentTarget: HTMLInputElement }) {
    const files = Array.from(e.currentTarget.files ?? []);
    e.currentTarget.value = '';
    void addFiles(files);
  }

  function paste(e: ClipboardEvent) {
    const files = imageFiles(e.clipboardData?.files);
    if (!files.length) return;
    e.preventDefault();
    void addFiles(files);
  }

  /** The box has a message that "Add without reply" can store. */
  const addable = $derived((text.trim() !== '' || images.length > 0) && !isCommand(text.trim()) && uploading === 0);

  function add() {
    if (!addable) return;
    onadd(text.trim(), images);
    images = [];
    attachError = null;
    text = '';
    clearDraft(draftKey);
  }

  /** Does what the Send button does (Enter in the instruction bar). */
  export function submit() {
    if (!running) send();
  }

  function send() {
    const line = text.trim();
    if (uploading) return;
    if (images.length && !isCommand(line)) {
      onsend(line, images);
      images = [];
      attachError = null;
      text = '';
      clearDraft(draftKey);
      return;
    }
    if (!line) {
      if (busy) return;
      ongenerate('new');
      return;
    }
    // A command is never sent as a message: it runs, or it says why not.
    if (isCommand(line)) {
      void run(line);
      return;
    }
    onsend(line, []);
    text = '';
    clearDraft(draftKey);
  }

  /** A tap on Send or Stop must not pull the cursor out of the box. */
  function keepFocus(e: PointerEvent) {
    e.preventDefault();
  }

  function keydown(e: KeyboardEvent) {
    // With nothing typed, arrows act on the chat: Up edits your last message,
    // Left and Right change the last reply's swipe.
    if (!text && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && !e.isComposing) {
      const k = e.key === 'ArrowUp' ? 'up' : e.key === 'ArrowLeft' ? 'left' : e.key === 'ArrowRight' ? 'right' : null;
      if (k && onarrow?.(k)) {
        e.preventDefault();
        return;
      }
    }
    if (listed) {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        picked = (picked + (e.key === 'ArrowDown' ? 1 : listed.length - 1)) % listed.length;
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        dismissed = text;
        return;
      }
      // Enter runs a name typed in full; before that, Enter and Tab finish the name.
      const whole = findCommand(text.slice(1)) !== undefined;
      if (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey && !coarse && !e.isComposing && !whole)) {
        e.preventDefault();
        pick(listed[picked] ?? listed[0]!);
        return;
      }
    }
    // Phones use the send button; Enter adds a line there.
    if (e.key === 'Enter' && !e.shiftKey && !coarse && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }
</script>

{#if commandError}
  <div class="command-error error" role="alert">
    <span>{commandError}</span>
    <button class="icon" aria-label={t('common.action.dismiss')} onclick={() => (commandError = null)}>✕</button>
  </div>
{/if}
{#if images.length || uploading || attachError}
  <div class="attached">
    {#each images as h, i (h)}
      <div class="thumb">
        <img src={thumbUrl(h)} alt={t('chat.attach.image', { n: String(i + 1) })} />
        <button class="icon remove" aria-label={t('chat.attach.remove', { n: String(i + 1) })} onclick={() => images.splice(i, 1)}>✕</button>
      </div>
    {/each}
    {#if uploading}<span class="muted small" role="status">{t('chat.attach.uploading')}</span>{/if}
    {#if attachError}<span class="error small" role="alert">{attachError}</span>{/if}
    {#if images.length && blindModel}
      <p class="muted small blind" title={t('chat.attach.noVisionHint', { checkAgain: t('settings.connections.checkAgain') })}>{t('chat.attach.noVision', { name: blindModel })}</p>
    {/if}
  </div>
{/if}
<div class="composer" onpaste={paste}>
  {#if listed}
    <ul class="commands" role="listbox" aria-label={t('chat.composer.commands')}>
      {#each listed as c, i (c.name)}
        <li role="option" aria-selected={i === picked}>
          <!-- Keeps the keyboard up on a phone: the box does not lose focus to the tap. -->
          <button class={{ on: i === picked }} tabindex="-1" onpointerdown={(e) => e.preventDefault()} onclick={() => pick(c)}>
            <code>{c.usage}</code>
            <span class="muted">{c.help}</span>
          </button>
        </li>
      {/each}
    </ul>
  {:else if commands !== null}
    <div class="commands none muted" role="status">{t('chat.composer.noMatch', { text })}</div>
  {/if}
  <div class="menu-wrap">
    <button class="icon" aria-label={t('chat.composer.more')} aria-haspopup="menu" aria-expanded={menu} onclick={() => (menu = !menu)}><Icon name="more" /></button>
    {#if menu}
      <div class="menu" role="menu" {@attach menuKeys(() => (menu = false))}>
        <button role="menuitem" disabled={!addable} onclick={() => ((menu = false), add())}>{t('chat.composer.addOnly')}</button>
        <button role="menuitem" onclick={() => ((menu = false), ongenerate('continue'))}>{t('chat.composer.continue')}</button>
        <button role="menuitem" onclick={() => ((menu = false), ongenerate('impersonate'))}>{t('chat.composer.impersonate')}</button>
        <button role="menuitem" onclick={() => ((menu = false), onguide())}>{t('chat.composer.guide')}</button>
        <button role="menuitem" onclick={() => ((menu = false), oninspect())}>{t('chat.composer.inspect')}</button>
        <button role="menuitem" onclick={() => ((menu = false), onquickreplies())}>{t('chat.composer.quickReplies')}</button>
        <button role="menuitem" onclick={() => ((menu = false), void run('/help'))}>{t('chat.composer.slashCommands')}</button>
      </div>
    {/if}
  </div>
  <IconButton icon="image" label={t('chat.attach.button')} hint={t('chat.attach.hint')} onclick={() => picker?.click()} />
  <input bind:this={picker} class="file" type="file" accept={IMAGE_TYPES.join(',')} multiple onchange={pickedFiles} />
  <ExpandBox label={t('chat.composer.label')} placement="beside"><LiveTextarea
    bind:this={box}
    bind:value={text}
    placeholder={restored ? t('chat.composer.placeholder') : t('chat.composer.placeholderLoading')}
    oninput={(v) => ((commandError = null), saveDraft(draftKey, v))}
    onkeydown={keydown}
  /></ExpandBox>
  {#if busy && !text.trim()}
    <button class="danger send" onpointerdown={keepFocus} onclick={onstop}>{t('chat.composer.stop')}</button>
  {:else}
    <button class="primary send" disabled={running || uploading > 0} onpointerdown={keepFocus} onclick={send}>{!text.trim() && !images.length ? t('chat.composer.reply') : isCommand(text) ? t('chat.composer.run') : t('chat.composer.send')}</button>
  {/if}
</div>

<style>
  .composer { position: relative; display: flex; gap: 6px; align-items: flex-end; padding: 8px; border-top: 1px solid var(--border); background: var(--bg-2); }
  .send { min-height: 40px; }
  .file { display: none; }
  .attached { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; padding: 8px 8px 0; border-top: 1px solid var(--border); background: var(--bg-2); }
  .attached .thumb { position: relative; line-height: 0; }
  .attached img { width: 64px; height: 64px; object-fit: cover; border-radius: var(--radius-sm); border: 1px solid var(--border); }
  .attached .remove { position: absolute; top: -6px; right: -6px; min-width: 24px; min-height: 24px; padding: 0; border-radius: 50%; background: var(--panel); font-size: var(--text-sm); line-height: 1; }
  .attached .blind { flex-basis: 100%; margin: 0; }
  .small { font-size: var(--text-sm); }
  .menu-wrap { position: relative; align-self: flex-end; }
  .menu { position: absolute; bottom: 100%; left: 0; display: grid; gap: 4px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius-md); padding: 6px; width: max-content; z-index: 10; }
  .menu button { text-align: left; }
  .commands { position: absolute; bottom: 100%; left: 0; right: 0; margin: 0; padding: 4px; list-style: none; max-height: min(45vh, 320px); overflow-y: auto; background: var(--panel); border: 1px solid var(--border); border-bottom: 0; border-radius: var(--radius-md) var(--radius-md) 0 0; z-index: 9; }
  .commands.none { padding: 8px 12px; font-size: var(--text-md); }
  .commands button { display: grid; gap: 2px; width: 100%; text-align: left; border: 0; background: transparent; padding: 8px 10px; min-height: 44px; border-radius: var(--radius-sm); }
  .commands button.on, .commands button:hover { background: var(--bg-2); }
  .commands code { font-size: var(--text-md); }
  .commands span { font-size: var(--text-sm); white-space: normal; }
  .command-error { display: flex; gap: 8px; align-items: flex-start; padding: 8px 14px; font-size: var(--text-md); border-top: 1px solid var(--border); background: var(--bg-2); }
  .command-error span { flex: 1; }
</style>
