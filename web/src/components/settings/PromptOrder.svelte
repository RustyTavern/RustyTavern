<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The order of the prompt's parts and their switches (PRM-18), for your
     defaults, a profile or a preset. Made anew for each of them, so a save
     on its way still goes to the one it was made for. -->
<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { t } from '../../lib/i18n/index.svelte';
  import { builtIn, KEEP_SUMMARIES, moveBefore, ORDER, PART_NAMES, readOrder, step, switchPart, type Part, type PartRow } from '../../lib/settings/promptParts';
  import { ScopeSettings } from '../../lib/settings/scope.svelte';
  import { wanted } from '../../lib/settings/wanted.svelte';
  import { askChoice, askText } from '../../lib/ui/dialog.svelte';
  import { RowDrag } from '../../lib/ui/rowDrag.svelte';
  import Icon from '../ui/Icon.svelte';
  import IconButton from '../ui/IconButton.svelte';
  import InfoPopover from '../ui/InfoPopover.svelte';
  import Select from '../ui/Select.svelte';

  interface Props {
    /** The scope to edit: `user`, `connection:3` or `preset:3`. */
    editing: string;
    presets: { id: number; name: string; has_order: boolean }[];
    connections: { id: number; name: string }[];
    /** Goes to another scope. */
    onedit: (scope: string) => void;
  }
  let { editing, presets, connections, onedit }: Props = $props();

  const [kind = 'user', id] = untrack(() => editing).split(':');
  const user = new ScopeSettings('user');
  const conn = new ScopeSettings();
  const preset = new ScopeSettings();
  const own = kind === 'connection' ? conn : kind === 'preset' ? preset : user;

  // What applies together with the one being edited: its connection and
  // preset, else the ones new chats use. The server picks them the same way.
  const connection = $derived.by(() => {
    if (kind === 'connection') return connections.find((c) => c.id === Number(id));
    const set = user.entries['connection']?.value;
    return connections.find((c) => c.id === set) ?? connections[0];
  });
  const active = $derived.by(() => {
    if (kind === 'preset') return presets.find((p) => p.id === Number(id));
    const set = (connection && conn.entries['preset']?.value) ?? user.entries['preset']?.value;
    return presets.find((p) => p.id === set);
  });

  const connectionId = $derived(connection?.id);
  const activeId = $derived(active?.id);
  $effect(() => {
    if (connectionId !== undefined) void untrack(() => conn.load(`connection:${connectionId}`));
  });
  $effect(() => {
    if (activeId !== undefined) void untrack(() => preset.load(`preset:${activeId}`));
  });
  onMount(() => {
    void user.load();
    const stops = [user, conn, preset].map((s) => s.follow());
    return () => stops.forEach((stop) => stop());
  });

  /** From the widest to the closest. A preset is closer, unless the profile itself picks it. */
  const chain = $derived.by(() => {
    const ofProfile = connection ? [{ settings: conn, scope: `connection:${connection.id}`, from: t('settings.promptOrder.from.connection', { name: connection.name }) }] : [];
    const ofPreset = active ? [{ settings: preset, scope: `preset:${active.id}`, from: t('settings.promptOrder.from.preset', { name: active.name }) }] : [];
    const picks = active !== undefined && conn.entries['preset']?.value === active.id;
    return [{ settings: user, scope: 'user', from: t('settings.promptOrder.from.defaults') }, ...(picks ? [...ofPreset, ...ofProfile] : [...ofProfile, ...ofPreset])];
  });
  const closest = (from: typeof chain, key: string) => from.filter((c) => c.settings.has(key)).at(-1);
  const loaded = $derived(own.loaded && chain.every((c) => c.settings.loaded));
  const upToOwn = $derived(chain.slice(0, chain.findIndex((c) => c.settings === own) + 1));
  const source = $derived(closest(upToOwn, ORDER));
  /** A closer one that is used instead of what is shown here. */
  const closer = $derived(closest(chain.slice(upToOwn.length), ORDER));
  const orderOf = (from: typeof source): PartRow[] => readOrder(from?.settings.get(ORDER, null)) ?? builtIn();
  const stored = $derived(orderOf(source));
  /** The order with the changes that are still being saved. Shown at once, so
   *  that no row moves under a press when the answer comes (#1217). */
  let ahead = $state.raw<PartRow[] | null>(null);
  const rows = $derived(ahead ?? stored);

  const automatic = $derived(user.get('summary_auto_every', 0) > 0 || user.get('summary_auto_idle', 0) > 0);
  const keeps = $derived(closest(upToOwn, KEEP_SUMMARIES)?.settings.get<boolean>(KEEP_SUMMARIES, false) === true);

  let list: HTMLUListElement | undefined = $state();
  let moved = $state('');
  let last: Promise<unknown> = Promise.resolve();
  type Change = (rows: PartRow[]) => PartRow[];
  /** The changes not answered yet: the one on its way, then those that wait. */
  const waiting: Change[] = [];

  /** Shows a change and runs its save after the earlier ones. */
  function queue(change: Change, send: () => Promise<unknown>): Promise<unknown> {
    waiting.push(change);
    ahead = change(rows);
    last = last.then(async () => {
      await send();
      waiting.shift();
      // From what is stored now: the save may have been refused.
      ahead = waiting.length ? waiting.reduce((now, next) => next(now), stored) : null;
    });
    return last;
  }

  /** Saves in turn, each from the order the one before it left. */
  function save(change: Change, more: Record<string, unknown> = {}): Promise<unknown> {
    return queue(change, () => own.setAll({ [ORDER]: change(stored), ...more }));
  }

  const drag = new RowDrag((from, before) => {
    const row = rows[from];
    // The row it was dropped before: the change runs again when `rows` has moved on.
    const target = rows[before]?.part ?? null;
    if (row) void place(row.part, (now) => moveBefore(now, row.part, target));
  });

  async function place(part: Part, change: Change) {
    await save(change);
    moved = t('settings.promptOrder.moved', { name: t(PART_NAMES[part]), place: rows.findIndex((r) => r.part === part) + 1, count: rows.length });
  }

  async function stepRow(part: Part, dir: -1 | 1) {
    const saved = place(part, (now) => step(now, part, dir));
    await keepFocus(part, dir);
    await saved;
    // A refused save moved it back.
    await keepFocus(part, dir);
  }

  async function keepFocus(part: Part, dir: -1 | 1) {
    await tick();
    // The moved row takes the focus along; at an end its button is off.
    if (document.activeElement !== document.body) return;
    const buttons = [...(list?.querySelectorAll<HTMLButtonElement>(`[data-part="${part}"] .steps button`) ?? [])];
    (buttons[dir < 0 ? 0 : 1]?.disabled ? buttons[dir < 0 ? 1 : 0] : buttons[dir < 0 ? 0 : 1])?.focus();
  }

  async function toggle(part: Part, box: HTMLInputElement) {
    const on = box.checked;
    let more = {};
    if (part === 'summary' && !on && automatic) {
      const answer = await askChoice(t('settings.promptOrder.summaryAsk'), [
        { value: 'pause', label: t('settings.promptOrder.summaryPause') },
        { value: 'keep', label: t('settings.promptOrder.summaryKeep') },
      ]);
      if (!answer) {
        box.checked = true;
        return;
      }
      more = { [KEEP_SUMMARIES]: answer === 'keep' };
    }
    const mine = save((now) => switchPart(now, part, on), more);
    await mine;
    // A refused save shows what is stored, which may redraw nothing.
    if (last === mine) box.checked = rows.find((r) => r.part === part)?.on ?? true;
  }

  function reset() {
    // All chats keep the answer: it has its own switch on Long chats.
    const answer = own !== user && own.has(KEEP_SUMMARIES) ? { [KEEP_SUMMARIES]: null } : {};
    const wider = () => orderOf(closest(upToOwn.slice(0, -1), ORDER));
    void queue(wider, () => own.setAll({ [ORDER]: null, ...answer }));
  }

  async function saveAsPreset() {
    const name = await askText(t('settings.promptOrder.saveAsName'), { confirm: t('common.action.save') });
    if (!name) return;
    await last;
    try {
      await http.post('/api/presets', { op_id: newOpId(), name, from_settings: editing });
      app.toast(t('settings.promptOrder.savedAs', { name }), 'info');
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function openPreset(e: MouseEvent) {
    wanted.preset = active?.id ?? null;
    void app.openSettingsPage('presets', e, 'presets.prompts');
  }
</script>

<div class="order" data-setting="prompt_parts_order" data-testid="prompt-order">
  <h2>{t('settings.promptOrder.title')} <InfoPopover name={t('settings.promptOrder.title')} text={t('settings.promptOrder.help')} /></h2>
  {#if !loaded}
    <p class="muted">{t('common.state.loading')}</p>
  {:else if active?.has_order}
    <p>{t('settings.promptOrder.fromEntries', { name: active.name })}</p>
    <div class="row"><button type="button" onclick={openPreset}>{t('settings.promptOrder.openEntries')}</button></div>
  {:else}
    <p class="muted small" data-testid="prompt-order-from">{!source ? t('settings.promptOrder.from.builtIn') : source.settings === own ? t('settings.promptOrder.from.here') : source.from}</p>
    {#if closer}
      <p class="note small">
        <span>{t('settings.promptOrder.closer')} {closer.from}</span>
        <button type="button" onclick={() => onedit(closer.scope)}>{t('settings.promptOrder.showCloser')}</button>
      </p>
    {/if}
    <ul bind:this={list} class={{ dragging: drag.now !== null }} aria-label={t('settings.promptOrder.title')}>
      {#each rows as r, i (r.part)}
        {const name = $derived(t(PART_NAMES[r.part]))}
        <li data-row={i} data-part={r.part} class={{ off: !r.on, dropBefore: drag.now?.over === i, dropAfter: drag.now?.over === rows.length && i === rows.length - 1 }}>
          <button type="button" class="handle" tabindex="-1" aria-label={t('settings.promptOrder.drag', { name })} title={t('settings.promptOrder.drag', { name })} {...drag.handle(i)}><Icon name="grip" /></button>
          <label class="name"><input type="checkbox" checked={r.on} onchange={(e) => void toggle(r.part, e.currentTarget)} /> <span>{name}</span></label>
          <span class="steps">
            <IconButton icon="up" label={t('settings.promptOrder.up', { name })} disabled={i === 0} onclick={() => void stepRow(r.part, -1)} />
            <IconButton icon="down" label={t('settings.promptOrder.down', { name })} disabled={i === rows.length - 1} onclick={() => void stepRow(r.part, 1)} />
          </span>
          {#if r.part === 'summary' && !r.on && automatic}
            <div class="answer">
              <span class="small" aria-hidden="true">{t('settings.promptOrder.automatic')}</span>
              <Select
                value={keeps ? 'keep' : 'pause'}
                label={t('settings.promptOrder.automatic')}
                options={[{ value: 'pause', label: t('settings.promptOrder.automaticPaused') }, { value: 'keep', label: t('settings.promptOrder.automaticKept') }]}
                onchange={(v) => (last = last.then(() => own.set(KEEP_SUMMARIES, v === 'keep')))}
              />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
    <p class="hidden" aria-live="polite">{moved}</p>
    {#if own.has(ORDER)}<div class="row"><button type="button" onclick={reset}>{t('settings.promptOrder.reset')}</button></div>{/if}
  {/if}
  {#if kind !== 'preset'}
    <div class="row">
      <button type="button" onclick={saveAsPreset}>{t('settings.promptOrder.saveAs')}</button>
      <span class="muted small">{t('settings.promptOrder.saveAsHint')}</span>
    </div>
  {/if}
</div>

<style>
  .order { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; margin-top: 12px; }
  h2 { margin: 0; font-size: var(--text-base); }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .row, .note { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 3px; }
  li { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; background: var(--panel-2); border-radius: var(--radius-md); padding: 2px 6px; position: relative; }
  li.off .name span { color: var(--muted); text-decoration: line-through; }
  li.dropBefore::before, li.dropAfter::after { content: ''; position: absolute; left: 0; right: 0; height: 2px; background: var(--accent); }
  li.dropBefore::before { top: -3px; }
  li.dropAfter::after { bottom: -3px; }
  .dragging { user-select: none; }
  .handle { touch-action: none; cursor: grab; background: none; border: 0; color: var(--muted); min-width: 36px; min-height: 36px; display: inline-flex; align-items: center; justify-content: center; }
  .name { flex: 1; min-width: 0; min-height: 36px; display: flex; align-items: center; gap: 8px; }
  .steps { display: flex; }
  .answer { flex-basis: 100%; display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; padding: 0 4px 6px 40px; }
  input[type='checkbox'] { width: 20px; height: 20px; }
  .hidden { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
</style>
