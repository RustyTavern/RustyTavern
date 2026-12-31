// SPDX-License-Identifier: AGPL-3.0-or-later
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { TabTarget } from '../api/types';
import { readFonts } from '../theme/fonts';
import type { Known } from './stored';
import { TOOL_ROUNDS } from './stored';
import { FIELDS, SYSTEM_PROMPT } from './generationFields';
import { changedSettings, findSettings, GROUPS, indexFor, PAGES, pageOfTab, pageShown, pageTab, type PageId, type Viewer } from './pages';

const everyone: Viewer = { admin: false, st: true, window: false, remote: false, notify: true, systemPrompts: true, summaryInside: true };
const admin: Viewer = { ...everyone, admin: true, window: true };
const pages = Object.keys(PAGES) as PageId[];

// Every setting and the page it is on. A setting that moves, changes its name
// here on purpose; one that disappears fails this.
const ALL: Record<PageId, string> = {
  connections: 'connections.service connections.address connections.key connection connections.model connections.profiles connections.password connections.style',
  replies:
    'replies.place max_tokens context_length finish_sentences @samplers lore_scan_depth lore_budget finish_sentences_tokens grammar_limit',
  presets: 'preset presets.edit presets.prompts presets.tools presets.add presets.import',
  prompt: 'prompt.place system_prompt system_prompt.import prompt_parts_order instruct_format instruct_templates utc_offset_minutes global_variables',
  tools: 'tool.roll_dice tool.current_time tool.ask_user tool_rounds mcp skills',
  personas: 'personas.default personas.add',
  world_info: 'lorebooks lore.priority lore.new lore.import',
  long_chats:
    'history_keep_newest recall_earlier recall_level recall_messages recall_share summary_auto_every summary_auto_save summary_hide summary_auto_idle summary_auto_when_off summary_keep_recent summary_connection summary_max_tokens summary_position summary_depth summary_prompt summary_template memory_hide memory_connection memory_max_tokens memory_prompt memory_combine_prompt tracker_every tracker_connection tracker_max_tokens tracker_in_prompt tracker_depth',
  memory: '',
  regex: 'regex.levels regex.add regex.import',
  appearance: 'ui.theme theme.import ui.dialogue_colors font.chat font.interface font.code ui.custom_css',
  tabs: 'notify notify.desktop ui.tab_mode ui.dialog_click_outside window.engine',
  keyboard:
    'keys.back keys.escape keys.enter keys.edit_last keys.swipe keys.tabs keys.close_tab keys.close_all keys.step_tabs keys.search keys.save',
  extensions: 'extensions.install extensions.catalog extensions.address extensions.files extensions.st',
  characters: 'library.follow_latest library.check_interval_days library.cleanup',
  cleanup: '',
  search: 'search.meaning search.open',
  files: 'interop.sillytavern card_folder jsonl',
  copy: 'copy.send copy.receive',
  account: 'account.logout devices devices.list',
  endpoints: 'endpoints.approve endpoints.media',
  undo: 'safe_mode snapshots.take',
  server: 'server.change accounts accounts.add jobs storage backups backups.hourly backups.daily backups.weekly backups.max_gb archive',
};

describe('the pages of Settings', () => {
  it('hold every setting', () => {
    for (const p of pages) {
      const ids = PAGES[p].settings.map((s) => (s.id.startsWith('sampler.') ? '@samplers' : s.id));
      expect([...new Set(ids)].join(' '), p).toBe(ALL[p]);
    }
    expect(PAGES.replies.settings.filter((s) => s.id.startsWith('sampler.')).length).toBeGreaterThan(15);
  });

  it('are each in the index once, or under a page that is', () => {
    const listed = GROUPS.flatMap((g) => g.pages);
    expect(new Set(listed).size).toBe(listed.length);
    for (const p of pages) expect(listed.includes(PAGES[p].under ?? p), p).toBe(true);
  });

  it('can be reached at every setting: a component names it', () => {
    const files = readdirSync('src/components', { recursive: true, encoding: 'utf8' }).filter((f) => f.endsWith('.svelte'));
    const code = files.map((f) => readFileSync(join('src/components', f), 'utf8')).join('\n');
    // Anchors made from a key: `sampler.${…}`, `tool.${…}`, `font.${…}` and the
    // rows of the Long chats page, of Reply settings and of backups.
    const rows = [...FIELDS, SYSTEM_PROMPT].map((f) => f.key);
    const made = /^(replies|prompt)\.place$|^(sampler|tool|font)\.|^(summary|memory|tracker|recall)_|^history_keep_newest$|^backups\./;
    for (const id of pages.flatMap((p) => PAGES[p].settings.map((s) => s.id))) {
      const said = new RegExp(`data-setting=(["{][^\\n>]*[\\s"'])?["']?${id.replaceAll('.', '\\.')}[\\s"']`).test(code);
      expect(said || made.test(id) || rows.includes(id), id).toBe(true);
    }
  });

  it('open from the tab kinds that were saved before there was an index', () => {
    const old: Record<string, PageId> = {
      generation: 'replies', prompt_format: 'prompt', summaries: 'long_chats', devices: 'account', admin: 'server',
      connections: 'connections', presets: 'presets', tools: 'tools', personas: 'personas', world_info: 'world_info',
      memory: 'memory', regex: 'regex', appearance: 'appearance', extensions: 'extensions', cleanup: 'cleanup',
      copy: 'copy', endpoints: 'endpoints',
    };
    for (const [kind, page] of Object.entries(old)) expect(pageOfTab({ kind } as TabTarget), kind).toBe(page);
    for (const p of pages) expect(pageOfTab(pageTab(p)), p).toBe(p);
    for (const kind of ['settings', 'search', 'trash', 'library']) expect(pageOfTab({ kind } as TabTarget)).toBeNull();
    expect(pageOfTab({ kind: 'settings_page', page: 'gone' })).toBeNull();
  });

  it('leave out what an account cannot use', () => {
    expect(pageShown('server', everyone)).toBe(false);
    expect(indexFor(everyone).flatMap((g) => g.pages)).not.toContain('server');
    expect(indexFor(admin).flatMap((g) => g.pages)).toContain('server');
    // Someone who is not an admin can still change the server of a desktop window.
    expect(findSettings('server', { ...everyone, remote: true }).map((f) => f.setting)).toContain('server.change');
    expect(findSettings('hourly backups', everyone)).toEqual([]);
    expect(findSettings('hourly backups', admin)[0]).toMatchObject({ page: 'server', setting: 'backups.hourly' });
    expect(findSettings('jsonl', { ...everyone, st: false })).toEqual([]);
  });
});

// What the list of changes leaves out, and why. A new setting gets `stored`
// in pages.ts, or a line here on purpose.
const NOT_LISTED: Record<string, string[]> = {
  'shown above the list, in use now': ['connection', 'preset', 'personas.default'],
  'a permission': ['tool.roll_dice', 'tool.current_time', 'tool.ask_user', 'endpoints.approve', 'endpoints.media'],
  'saved by each device as it starts': ['utc_offset_minutes'],
  'for the whole server: fewer backups deletes files, and the window needs a restart': [
    'window.engine', 'backups.hourly', 'backups.daily', 'backups.weekly', 'backups.max_gb',
  ],
  'things you made': ['instruct_templates', 'global_variables', 'mcp', 'skills', 'lore.priority', 'devices', 'devices.list', 'accounts'],
  'which place a page changes': ['replies.place', 'prompt.place', 'regex.levels'],
  'a button, a form or something to read': [
    'connections.service', 'connections.address', 'connections.key', 'connections.model', 'connections.profiles', 'connections.password', 'connections.style', 'presets.edit', 'presets.prompts', 'presets.tools',
    'presets.add', 'presets.import', 'system_prompt.import', 'personas.add', 'lore.new', 'lore.import', 'regex.add', 'regex.import',
    'theme.import', 'notify', 'extensions.install', 'extensions.catalog', 'extensions.address', 'extensions.files', 'extensions.st',
    'library.cleanup', 'search.open', 'copy.send', 'copy.receive', 'account.logout', 'safe_mode', 'snapshots.take', 'server.change',
    'accounts.add', 'jobs', 'storage', 'backups', 'archive',
  ],
};

describe('what was changed', () => {
  const known = (values: Record<string, unknown> = {}, more: Partial<Known> = {}): Known => ({
    entries: Object.fromEntries(Object.entries(values).map(([k, value]) => [k, { value, rev: 1 }])),
    connections: [{ id: 3, name: 'Kobold' }],
    fonts: readFonts(() => null),
    notify: false,
    ...more,
  });
  const listed = (k: Known, v = admin) => changedSettings(v, k).map((c) => [c.setting.id, c.value]);

  it('knows every setting the find box knows, or why it is left out', () => {
    const out = new Set(Object.values(NOT_LISTED).flat());
    for (const s of pages.flatMap((p) => PAGES[p].settings)) {
      expect(!!s.stored, s.id).toBe(!out.has(s.id) && !s.id.startsWith('keys.'));
    }
  });

  it('is nothing without stored values, or with ones equal to the built-in ones', () => {
    expect(listed(known())).toEqual([]);
    const same = {
      max_tokens: 300, finish_sentences: false, finish_sentences_tokens: 40, grammar_limit: 25, lore_scan_depth: 2, instruct_format: 'auto', tool_rounds: TOOL_ROUNDS,
      lorebooks: [], summary_hide: true, tracker_every: 1, 'ui.theme': 'dark', 'ui.dialogue_colors': false, 'ui.custom_css': '', 'ui.tab_mode': 'in_app',
      'ui.dialog_click_outside': 'smart', 'library.follow_latest': false, 'library.check_interval_days': 7, 'search.meaning': false,
      'interop.sillytavern': true, 'library.folder': false, 'chats.jsonl': false, prompt_parts_order: [],
    };
    expect(listed(known(same))).toEqual([]);
  });

  it('is said in words, in the order of the index', () => {
    const values = {
      max_tokens: 400, samplers: { temperature: 0.9 }, finish_sentences: true, system_prompt: `Write.\n\n${'long '.repeat(40)}`,
      prompt_parts_order: [{ part: 'summary', on: false }], instruct_format: 'chatml', tool_rounds: 8, lorebooks: [1, 2],
      summary_auto_every: 20, summary_connection: 3, summary_position: 'depth', summary_depth: 6, tracker_every: 0, tracker_connection: 9,
      'ui.theme': 'light', 'ui.tab_mode': 'browser', 'ui.dialog_click_outside': 'never', 'library.check_interval_days': 14,
      'interop.sillytavern': false, 'library.folder': true,
    };
    const fonts = readFonts((k) => ({ 'rt.font.chat': 'serif', 'rt.chat_font_size': '18' })[k] ?? null);
    const got = listed(known(values, { fonts, notify: true }), { ...admin, st: false });
    const prompt = got.find(([id]) => id === 'system_prompt')![1]!;
    expect(prompt).toMatch(/^Write\. long long .*…$/);
    expect([...prompt].length).toBeLessThanOrEqual(80);
    expect(got.filter(([id]) => id !== 'system_prompt')).toEqual([
      ['max_tokens', '400 tokens'], ['finish_sentences', 'On'], ['sampler.temperature', '0.9'], ['prompt_parts_order', 'Your own order'],
      ['instruct_format', 'chatml'], ['tool_rounds', '8'], ['lorebooks', '2 lorebooks'], ['summary_auto_every', '20 messages'],
      ['summary_connection', 'Kobold'], ['summary_position', 'Inside the history'], ['summary_depth', '6'], ['tracker_every', 'Off'],
      ['tracker_connection', 'A deleted connection'], ['ui.theme', 'Light'], ['font.chat', 'Serif, 18 px'], ['notify.desktop', 'On'],
      ['ui.tab_mode', 'Browser tabs'], ['ui.dialog_click_outside', 'Never'], ['library.check_interval_days', '14'],
      ['interop.sillytavern', 'Off'], ['card_folder', 'On'],
    ]);
  });

  it('leaves out other stored things', () => {
    expect(listed(known({ 'tool.roll_dice': 'ask', connection: 3, preset: 1, 'tags.vocabulary': ['a'], utc_offset_minutes: 60, global_variables: { a: 1 }, 'media.site.x': true }))).toEqual([]);
  });

  it('shows the summary depth only where it has a row', () => {
    expect(listed(known({ summary_depth: 6 }), { ...admin, summaryInside: false })).toEqual([]);
  });

  it('knows the number of tool rounds of the server', () => {
    expect(readFileSync('../crates/rt-engine/src/tools.rs', 'utf8')).toMatch(new RegExp(`DEFAULT_ROUNDS: \\w+ = ${TOOL_ROUNDS};`));
  });
});

describe('finding a setting', () => {
  const find = (q: string) => findSettings(q, everyone);

  it('looks in names first, then in help texts and page names', () => {
    const hits = find('temperature');
    expect(hits[0]).toMatchObject({ page: 'replies', setting: 'sampler.temperature' });
    expect(find('130 MB')).toMatchObject([{ page: 'search', setting: 'search.meaning' }]);
    expect(find('regex scripts')[0]).toMatchObject({ page: 'regex', setting: null });
  });

  it('needs every word, in any order and any case', () => {
    expect(find('PENALTY repetition')[0]).toMatchObject({ setting: 'sampler.rep_pen' });
    expect(find('repetition zebra')).toEqual([]);
  });

  it('finds nothing for an empty box', () => {
    expect(find('')).toEqual([]);
    expect(find('   ')).toEqual([]);
  });
});
