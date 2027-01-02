<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Regex scripts (PRM-07): global ones and a character's, in order, each
     saved as its own settings key with its revision. The test box runs the
     script in the form on sample text through the server, with the same
     bounds a chat uses. -->
<script lang="ts">
  import { tabKeys } from '../../lib/ui/arrowKeys';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { CardRegexScripts, ImportRegex, RegexImported, RegexScript, RegexTestResult } from '../../lib/api/types';
  import type { CharacterPick } from '../../lib/chat/characters';
  import { t } from '../../lib/i18n/index.svelte';
  import { FLAGS, hasFlag, moved, newKey, nextOrder, scriptsOf, shown, trimLines, withFlag, type Listed } from '../../lib/settings/regex';
  import { ScopeSettings } from '../../lib/settings/scope.svelte';
  import CharacterPicker from '../CharacterPicker.svelte';

  const global = new ScopeSettings('user');
  /** The scripts of the character shown. Each pick makes a new view, so a save
   *  that began on one character stays with it when another is picked (#1041). */
  let own = $state.raw<ScopeSettings | null>(null);
  let level = $state<'global' | 'character'>('global');
  let character = $state<CharacterPick | null>(null);
  let picking = $state(false);
  let card = $state<CardRegexScripts | null>(null);
  let busy = $state(false);

  const view = $derived(level === 'global' ? global : own);
  const list = $derived(view ? scriptsOf(view.entries) : []);
  const levelName = $derived(level === 'global' ? t('settings.regex.global') : (character?.name ?? t('settings.regex.character')));
  const pending = $derived(card ? card.scripts.filter((s) => !s.added) : []);

  /** The script in the form: a key when changing one, `new` when adding. */
  let editing = $state<string | null>(null);
  let form = $state<RegexScript>(blank());
  let trimText = $state('');
  let sample = $state('');
  let result = $state<RegexTestResult | null>(null);

  const FLAG_LABEL = {
    g: 'settings.regex.flag.g',
    i: 'settings.regex.flag.i',
    m: 'settings.regex.flag.m',
    s: 'settings.regex.flag.s',
  } as const;

  function nameOf(s: Listed): string {
    return s.script.name || t('settings.regex.unnamed');
  }

  function blank(): RegexScript {
    return { name: '', pattern: '', flags: 'g', replacement: '', on_input: false, on_output: true, prompt_only: false, enabled: true, order: 0 };
  }

  onMount(() => {
    void global.load('user');
    return global.follow();
  });
  $effect(() => own?.follow());

  async function pick(c: CharacterPick) {
    character = c;
    picking = false;
    editing = null;
    card = null;
    own = new ScopeSettings(`character:${c.id}`);
    await own.load();
    await loadCard();
  }

  async function loadCard() {
    const id = character?.id;
    if (id === undefined) return;
    try {
      const answer = await http.get<CardRegexScripts>(`/api/regex/card/${id}`);
      // A slow answer for a character no longer shown would offer its scripts here.
      if (character?.id === id) card = answer;
    } catch (e) {
      if (character?.id === id) app.toast(errText(e), 'error');
    }
  }

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    try {
      await fn();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function open(s: Listed | null) {
    editing = s ? s.key : 'new';
    form = s ? { ...s.script } : blank();
    trimText = (s?.script.trim ?? []).join('\n');
    result = null;
  }

  function save(key: string, value: RegexScript | null): Promise<boolean> {
    return view ? view.set(key, value) : Promise.resolve(false);
  }

  function saveForm() {
    if (!form.pattern) return;
    const trim = trimLines(trimText);
    const saved = form;
    const value: RegexScript = { ...form, trim: trim.length ? trim : undefined };
    const key = editing === 'new' || editing === null ? newKey() : editing;
    if (editing === 'new') value.order = nextOrder(list);
    void run(async () => {
      // Only the form that was saved closes, not one opened since.
      if ((await save(key, value)) && form === saved) editing = null;
    });
  }

  function remove(s: Listed) {
    const from = view;
    if (!from) return;
    void run(async () => {
      if (!(await from.set(s.key, null))) return;
      const kept = { ...s.script };
      app.toast(t('settings.regex.deleted', { name: s.script.name || t('settings.regex.unnamed') }), 'info', {
        label: t('common.action.undo'),
        // Another view may show the same character by now.
        run: () => void (own?.scope === from.scope ? own : from).set(s.key, kept),
      });
    });
  }

  function move(s: Listed, dir: -1 | 1) {
    const from = view;
    if (!from) return;
    void run(async () => {
      for (const c of moved(list, s.key, dir)) {
        const cur = scriptsOf(from.entries).find((x) => x.key === c.key);
        if (cur && !(await from.set(c.key, { ...cur.script, order: c.order }))) return;
      }
    });
  }

  let testTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const body = { pattern: form.pattern, flags: form.flags, replacement: form.replacement, trim: trimLines(trimText), text: sample };
    clearTimeout(testTimer);
    if (!body.pattern) {
      result = null;
      return;
    }
    testTimer = setTimeout(() => {
      http
        .post<RegexTestResult>('/api/regex/test', body)
        .then((r) => (result = r))
        .catch((e) => (result = { error: errText(e) }));
    }, 250);
  });

  function importFile(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget;
    const file = input.files?.[0];
    input.value = '';
    const into = view;
    if (!file || !into) return;
    void run(async () => {
      let scripts: unknown;
      try {
        scripts = JSON.parse(await file.text());
      } catch {
        throw new Error(t('settings.regex.notJson', { file: file.name }));
      }
      const body: ImportRegex = { op_id: newOpId(), scope: into.scope, scripts };
      const r = await http.post<RegexImported>('/api/regex/import', body);
      await into.load();
      report(t('settings.regex.imported', { count: r.imported }), r);
    });
  }

  function report(head: string, r: RegexImported) {
    const parts = [head];
    if (r.unchanged) parts.push(t('settings.regex.unchanged', { count: r.unchanged }));
    if (r.skipped.length) parts.push(t('settings.regex.skipped', { list: r.skipped.join('; ') }));
    app.toast(parts.join(' '), 'info');
  }

  function allowCard() {
    const into = own;
    if (!character || !into) return;
    const id = character.id;
    void run(async () => {
      const r = await http.post<RegexImported>(`/api/regex/card/${id}/allow`, { op_id: newOpId() });
      await into.load();
      await loadCard();
      report(t('settings.regex.card.allowed', { count: r.imported }), { ...r, skipped: [] });
    });
  }
</script>

<section class="regex">
  <h1>{t('settings.index.page.regex')}</h1>
  <p class="muted small">{t('settings.regex.intro')}</p>

  <div class="levels" data-setting="regex.levels" role="tablist" {@attach tabKeys()} aria-label={t('settings.regex.levels')}>
    <button role="tab" aria-selected={level === 'global'} tabindex={level === 'global' ? 0 : -1} class={{ on: level === 'global' }} onclick={() => ((level = 'global'), (editing = null))}>{t('settings.regex.global')}</button>
    <button role="tab" aria-selected={level === 'character'} tabindex={level === 'character' ? 0 : -1} class={{ on: level === 'character' }} onclick={() => ((level = 'character'), (editing = null), (picking = !character))}>{character ? character.name : t('settings.regex.character')}</button>
  </div>

  {#if level === 'character' && (picking || !character)}
    <p class="muted small">{t('settings.regex.pickCharacter')}</p>
    <CharacterPicker selected={character ? [character.id] : []} onpick={(c) => void pick(c)} />
  {:else}
    {#if level === 'character'}
      <div class="acts left"><button onclick={() => (picking = true)}>{t('settings.regex.changeCharacter')}</button></div>
      {#if pending.length}
        <div class="card" role="region" aria-label={t('settings.regex.card.title')}>
          <p class="small">{t('settings.regex.card.pending', { count: pending.length })}</p>
          <ul>
            {#each pending as s (s.key)}
              <li><b>{s.name || t('settings.regex.unnamed')}</b> <code>{shown(s)}</code></li>
            {/each}
          </ul>
          <div class="acts left"><button class="primary" disabled={busy} onclick={allowCard}>{t('settings.regex.card.allow')}</button></div>
        </div>
      {/if}
    {/if}

    {#if list.length === 0}<p class="muted small">{t('settings.regex.empty')}</p>{/if}
    <ul class="scripts">
      {#each list as s, i (s.key)}
        <li class={{ off: !s.script.enabled }}>
          <div class="top">
            <label class="check"><input type="checkbox" checked={s.script.enabled} disabled={busy} aria-label={t('settings.regex.on')} onchange={(e) => run(() => save(s.key, { ...s.script, enabled: e.currentTarget.checked }))} /></label>
            <b>{nameOf(s)}</b>
            {#if s.script.on_input}<span class="tag">{t('settings.regex.tag.input')}</span>{/if}
            {#if s.script.on_output}<span class="tag">{t('settings.regex.tag.output')}</span>{/if}
            {#if !s.script.on_input && !s.script.on_output}<span class="tag">{t('settings.regex.tag.runsNowhere')}</span>{/if}
            {#if s.script.prompt_only}<span class="tag">{t('settings.regex.tag.promptOnly')}</span>{/if}
            {#if s.script.origin === 'st'}<span class="tag">{t('settings.regex.tag.st')}</span>{/if}
            {#if s.script.origin === 'card'}<span class="tag">{t('settings.regex.tag.card')}</span>{/if}
            <span class="spacer"></span>
            <button class="icon" aria-label={t('settings.regex.moveUp', { name: nameOf(s) })} disabled={busy || i === 0} onclick={() => move(s, -1)}>↑</button>
            <button class="icon" aria-label={t('settings.regex.moveDown', { name: nameOf(s) })} disabled={busy || i === list.length - 1} onclick={() => move(s, 1)}>↓</button>
          </div>
          <code>{shown(s.script)} → {s.script.replacement}</code>
          <div class="acts">
            <button disabled={busy} onclick={() => open(s)}>{t('common.action.edit')}</button>
            <button class="danger" disabled={busy} onclick={() => remove(s)}>{t('common.action.delete')}</button>
          </div>
        </li>
      {/each}
    </ul>

    {#if editing !== null}
      <form onsubmit={(e) => (e.preventDefault(), saveForm())}>
        <h2>{editing === 'new' ? t('settings.regex.newTitle', { level: levelName }) : t('settings.regex.editTitle')}</h2>
        <label>{t('settings.regex.name')} <input bind:value={form.name} /></label>
        <label>{t('settings.regex.pattern')} <input bind:value={form.pattern} class="mono" spellcheck="false" autocomplete="off" /></label>
        <p class="muted small">{t('settings.regex.patternHelp')}</p>
        <fieldset>
          <legend>{t('settings.regex.flags')}</legend>
          {#each FLAGS as f (f)}
            <label class="check"><input type="checkbox" checked={hasFlag(form.flags, f)} onchange={(e) => (form.flags = withFlag(form.flags, f, e.currentTarget.checked))} /> {t(FLAG_LABEL[f])}</label>
          {/each}
        </fieldset>
        <label>{t('settings.regex.replacement')} <input bind:value={form.replacement} class="mono" spellcheck="false" autocomplete="off" /></label>
        <p class="muted small">{t('settings.regex.replacementHelp')}</p>
        <label>{t('settings.regex.trim')} <ExpandBox label={t('settings.regex.trim')}><textarea bind:value={trimText} rows="2" class="mono"></textarea></ExpandBox></label>
        <p class="muted small">{t('settings.regex.trimHelp')}</p>
        <fieldset>
          <legend>{t('settings.regex.runsOn')}</legend>
          <label class="check"><input type="checkbox" bind:checked={form.on_input} /> {t('settings.regex.onInput')}</label>
          <label class="check"><input type="checkbox" bind:checked={form.on_output} /> {t('settings.regex.onOutput')}</label>
          <label class="check"><input type="checkbox" bind:checked={form.prompt_only} /> {t('settings.regex.promptOnly')}</label>
          <p class="muted small">{form.prompt_only ? t('settings.regex.promptHelp') : t('settings.regex.storedHelp')}</p>
        </fieldset>
        <label class="check"><input type="checkbox" bind:checked={form.enabled} /> {t('settings.regex.enabled')}</label>

        <fieldset class="test">
          <legend>{t('settings.regex.test')}</legend>
          <label>{t('settings.regex.testText')} <ExpandBox label={t('settings.regex.testText')}><textarea bind:value={sample} rows="3" placeholder={t('settings.regex.testPlaceholder')}></textarea></ExpandBox></label>
          {#if result?.error}
            <p class="error small" role="alert">{result.error}</p>
          {:else if result?.text !== undefined && sample}
            <div class="small">{t('settings.regex.testResult')}</div>
            <pre class="result" data-testid="regex-result">{result.text}</pre>
          {/if}
        </fieldset>
        <div class="acts">
          <button type="button" onclick={() => (editing = null)}>{t('common.action.cancel')}</button>
          <button class="primary" disabled={busy || !form.pattern || !!result?.error}>{t('common.action.save')}</button>
        </div>
      </form>
    {:else}
      <div class="acts left">
        <button class="primary" data-setting="regex.add" disabled={busy || !view} onclick={() => open(null)}>{t('settings.regex.add')}</button>
        {#if app.stEnabled}
          <label class="file" data-setting="regex.import">
            <input type="file" accept=".json,application/json" disabled={busy} onchange={importFile} />
            <span>{t('settings.regex.importFile')}</span>
          </label>
        {/if}
      </div>
      {#if app.stEnabled}<p class="muted small">{t('settings.regex.importTo', { level: levelName })}</p>{/if}
    {/if}
  {/if}
</section>

<style>
  .regex { display: grid; gap: 10px; max-width: 720px; padding: 12px; }
  h1 { margin: 0; font-size: var(--text-3xl); }
  h2 { margin: 0; font-size: var(--text-base); }
  .levels { display: flex; gap: 6px; flex-wrap: wrap; }
  .levels button { border-radius: var(--radius-lg); min-height: 36px; }
  .levels button.on { border-color: var(--accent-2); background: var(--bg-2); }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; }
  .scripts li { background: var(--bg-2); border-radius: var(--radius-md); padding: 8px 10px; display: grid; gap: 6px; min-width: 0; }
  .scripts li.off b, .scripts li.off code { color: var(--muted); }
  .top, .acts { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .acts { justify-content: flex-end; }
  .acts.left { justify-content: flex-start; }
  .spacer { flex: 1; }
  code, .mono { font-family: var(--mono); font-size: var(--code-box-size); overflow-wrap: anywhere; }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--bg); white-space: nowrap; }
  .small { font-size: var(--text-sm); margin: 0; }
  .card { border: 1px solid var(--accent-2); border-radius: var(--radius-md); padding: 8px 10px; display: grid; gap: 6px; }
  form { display: grid; gap: 8px; background: var(--bg-2); border-radius: var(--radius-md); padding: 10px; }
  form label { display: grid; gap: 4px; font-size: var(--text-md); }
  label.check { display: flex; gap: 6px; align-items: center; }
  fieldset { border: 1px solid var(--border); border-radius: var(--radius-md); display: grid; gap: 6px; padding: 8px; }
  input:not([type]), textarea { width: 100%; }
  textarea { resize: vertical; }
  .result { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; background: var(--bg); padding: 6px; border-radius: var(--radius-sm); }
  .file { position: relative; display: inline-flex; }
  .file input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .file span { border: 1px solid var(--border); border-radius: var(--radius); padding: 6px 12px; min-height: 36px; display: inline-flex; align-items: center; }
  .file:focus-within span { border-color: var(--accent-2); }
</style>
