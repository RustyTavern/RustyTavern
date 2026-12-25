// SPDX-License-Identifier: AGPL-3.0-or-later
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { TabTarget } from '../api/types';
import { FIELDS, SYSTEM_PROMPT } from './generationFields';
import { findSettings, GROUPS, indexFor, PAGES, pageOfTab, pageShown, pageTab, type PageId, type Viewer } from './pages';

const everyone: Viewer = { admin: false, st: true, window: false, remote: false, notify: true, systemPrompts: true };
const admin: Viewer = { ...everyone, admin: true, window: true };
const pages = Object.keys(PAGES) as PageId[];

// Every setting and the page it is on. A setting that moves, changes its name
// here on purpose; one that disappears fails this.
const ALL: Record<PageId, string> = {
  connections: 'connections.service connections.address connections.key connection connections.style',
  replies:
    'replies.place max_tokens context_length finish_sentences @samplers lore_scan_depth lore_budget finish_sentences_tokens',
  presets: 'preset presets.edit presets.prompts presets.tools presets.add presets.import',
  prompt: 'prompt.place system_prompt system_prompt.import prompt_parts_order instruct_format instruct_templates utc_offset_minutes global_variables',
  tools: 'tool.roll_dice tool.current_time tool.ask_user tool_rounds mcp skills',
  personas: 'personas.default personas.add',
  world_info: 'lorebooks lore.priority lore.new lore.import',
  long_chats:
    'history_keep_newest summary_auto_every summary_auto_save summary_hide summary_auto_idle summary_auto_when_off summary_keep_recent summary_connection summary_max_tokens summary_position summary_prompt summary_template memory_hide memory_connection memory_max_tokens memory_prompt memory_combine_prompt tracker_every tracker_connection tracker_max_tokens tracker_in_prompt tracker_depth',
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
    const made = /^(replies|prompt)\.place$|^(sampler|tool|font)\.|^(summary|memory|tracker)_|^history_keep_newest$|^backups\./;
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
