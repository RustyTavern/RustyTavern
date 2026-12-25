// SPDX-License-Identifier: AGPL-3.0-or-later
// What Settings holds: its groups, its pages and the settings on each. The
// index, the find box and the tab titles all read this. A setting is found on
// the page by `data-setting`, which can name several ids. Pure apart from the
// texts, so it is unit tested.

import type { TabTarget } from '../api/types';
import { t } from '../i18n/index.svelte';
import { SAMPLERS } from './generationFields';

/** What decides whether someone sees a page or a setting. */
export interface Viewer {
  admin: boolean;
  /** SillyTavern support is on. */
  st: boolean;
  /** The page is in the desktop window of this computer. */
  window: boolean;
  /** The page is in a desktop window that shows another computer's server. */
  remote: boolean;
  /** This browser can show desktop notifications. */
  notify: boolean;
  /** There are imported system prompts to pick from. */
  systemPrompts: boolean;
}

export interface Setting {
  id: string;
  name: () => string;
  help?: () => string;
  when?: (v: Viewer) => boolean;
}

interface Page {
  title: () => string;
  /** Kinds from before there was an index, still used so saved tabs open. */
  kind?: Exclude<TabTarget['kind'], 'chat' | 'character' | 'creator' | 'extension' | 'settings_page'>;
  /** Not in the index: reached from this page, which stays marked. */
  under?: PageId;
  when?: (v: Viewer) => boolean;
  settings: Setting[];
}

const st = (v: Viewer) => v.st;
const admin = (v: Viewer) => v.admin;

const PAGE_IDS = [
  'connections', 'replies', 'presets', 'prompt', 'tools',
  'personas', 'world_info', 'long_chats', 'memory', 'regex',
  'appearance', 'tabs', 'keyboard', 'extensions',
  'characters', 'cleanup', 'search', 'files', 'copy',
  'account', 'endpoints', 'undo', 'server',
] as const;

export type PageId = (typeof PAGE_IDS)[number];

export const PAGES: Record<PageId, Page> = {
  connections: {
    title: () => t('settings.index.page.connections'),
    kind: 'connections',
    settings: [
      { id: 'connections.service', name: () => t('settings.connections.service') },
      { id: 'connections.address', name: () => t('settings.connections.address'), help: () => t('settings.connections.intro', { example: 'http://127.0.0.1:5001' }) },
      { id: 'connections.key', name: () => t('settings.connections.apiKey'), help: () => t('settings.connections.keysStored') },
      { id: 'connection', name: () => t('settings.connections.useForReplies') },
      { id: 'connections.style', name: () => t('settings.connections.chatCompletions'), help: () => t('settings.connections.found.chatStyle') },
    ],
  },
  replies: {
    title: () => t('settings.index.page.replies'),
    kind: 'generation',
    settings: [
      { id: 'preset', name: () => t('settings.generation.activeTitle') },
      { id: 'max_tokens', name: () => t('settings.generation.replyLength'), help: () => t('settings.generation.help.replyLength') },
      { id: 'context_length', name: () => t('settings.generation.contextSize'), help: () => t('settings.generation.help.contextSize') },
      { id: 'finish_sentences', name: () => t('settings.generation.finishSentences'), help: () => t('settings.generation.help.finishSentences') },
      { id: 'finish_sentences_tokens', name: () => t('settings.generation.finishBudget'), help: () => t('settings.generation.help.finishBudget') },
      ...SAMPLERS.map((s) => ({ id: `sampler.${s.key}`, name: () => t(s.label), help: () => t(s.help) })),
      { id: 'lore_scan_depth', name: () => t('settings.generation.scanDepth'), help: () => t('settings.generation.help.scanDepth') },
      { id: 'lore_budget', name: () => t('settings.generation.budget'), help: () => t('settings.generation.help.budget') },
      { id: 'prompt_parts_order', name: () => t('settings.promptOrder.title'), help: () => t('settings.promptOrder.help') },
      { id: 'system_prompt', name: () => t('settings.generation.systemPromptTitle'), help: () => t('settings.generation.help.systemPrompt') },
    ],
  },
  presets: {
    title: () => t('settings.index.page.presets'),
    kind: 'presets',
    settings: [
      { id: 'presets.edit', name: () => t('settings.presets.pick'), help: () => t('settings.presets.intro') },
      { id: 'presets.prompts', name: () => t('settings.presets.prompts.title'), help: () => t('settings.presets.prompts.help') },
      { id: 'presets.tools', name: () => t('settings.presets.tools.title'), help: () => t('settings.presets.tools.help') },
      { id: 'presets.import', name: () => t('settings.presets.importFile'), when: st },
    ],
  },
  prompt: {
    title: () => t('settings.index.page.prompt'),
    kind: 'prompt_format',
    settings: [
      { id: 'instruct_format', name: () => t('settings.promptFormat.instructTitle'), help: () => t('settings.promptFormat.instructAbout') },
      { id: 'instruct_templates', name: () => t('settings.promptFormat.templatesTitle') },
      { id: 'system_prompt.import', name: () => t('settings.promptFormat.systemPromptTitle'), help: () => t('settings.promptFormat.systemPromptAbout'), when: (v) => v.systemPrompts },
      { id: 'utc_offset_minutes', name: () => t('settings.promptFormat.timeZoneTitle'), help: () => t('settings.promptFormat.timeZoneAbout', { time: '{{time}}', date: '{{date}}', weekday: '{{weekday}}', offset: '…' }) },
      { id: 'global_variables', name: () => t('settings.promptFormat.globalsTitle'), help: () => t('settings.promptFormat.globalsAbout', { get: '{{getglobalvar::name}}', set: '{{setglobalvar::name::value}}' }) },
    ],
  },
  tools: {
    title: () => t('settings.index.page.tools'),
    kind: 'tools',
    settings: [
      { id: 'tool.roll_dice', name: () => t('chat.tools.name.rollDice'), help: () => t('chat.tools.about.rollDice') },
      { id: 'tool.current_time', name: () => t('chat.tools.name.currentTime'), help: () => t('chat.tools.about.currentTime') },
      { id: 'tool.ask_user', name: () => t('chat.tools.name.askUser'), help: () => t('chat.tools.about.askUser') },
      { id: 'tool_rounds', name: () => t('settings.tools.rounds'), help: () => t('settings.tools.roundsAbout') },
      { id: 'mcp', name: () => t('settings.mcp.title'), help: () => t('settings.mcp.intro') },
      { id: 'skills', name: () => t('settings.skills.title'), help: () => t('settings.skills.intro') },
    ],
  },
  personas: {
    title: () => t('settings.index.page.personas'),
    kind: 'personas',
    settings: [
      { id: 'personas.default', name: () => t('settings.personas.makeDefault'), help: () => t('settings.personas.intro', { macro: '{{user}}' }) },
      { id: 'personas.add', name: () => t('settings.personas.add') },
    ],
  },
  world_info: {
    title: () => t('settings.index.page.worldInfo'),
    kind: 'world_info',
    settings: [
      { id: 'lorebooks', name: () => t('settings.worldInfo.useEverywhere'), help: () => t('settings.worldInfo.intro') },
      { id: 'lore.priority', name: () => t('settings.worldInfo.priority'), help: () => t('settings.worldInfo.priorityHelp') },
      { id: 'lore.new', name: () => t('settings.worldInfo.newBook') },
      { id: 'lore.import', name: () => t('settings.worldInfo.importJson'), when: st },
    ],
  },
  long_chats: {
    title: () => t('settings.index.page.longChats'),
    kind: 'summaries',
    settings: [
      { id: 'summary_hide', name: () => t('summary.hide'), help: () => t('summary.hideHint') },
      { id: 'history_keep_newest', name: () => t('summary.keepNewest'), help: () => t('summary.keepNewestHint') },
      { id: 'summary_keep_recent', name: () => t('summary.keepRecent'), help: () => t('summary.keepRecentHint') },
      { id: 'summary_position', name: () => t('summary.position'), help: () => `${t('summary.beforeHistory')} · ${t('summary.atDepth')}` },
      { id: 'summary_template', name: () => t('summary.template'), help: () => t('summary.templateHint', { marker: '{{summary}}' }) },
      { id: 'summary_prompt', name: () => t('summary.prompt'), help: () => t('summary.promptHint') },
      { id: 'summary_max_tokens', name: () => t('summary.maxTokens'), help: () => t('summary.maxTokensHint', { count: 600 }) },
      { id: 'summary_connection', name: () => t('summary.connection') },
      { id: 'summary_auto_every', name: () => t('summary.autoEvery'), help: () => t('summary.autoHint') },
      { id: 'summary_auto_idle', name: () => t('summary.autoIdle'), help: () => t('summary.autoHint') },
      { id: 'summary_auto_when_off', name: () => t('summary.autoWhenOff'), help: () => t('summary.autoWhenOffHint') },
      { id: 'summary_auto_save', name: () => t('summary.autoSave'), help: () => t('summary.autoSaveHint') },
    ],
  },
  memory: {
    title: () => t('settings.index.page.memory'),
    kind: 'memory',
    settings: [
      { id: 'memory_hide', name: () => t('memory.page.hide'), help: () => t('memory.page.hideHint') },
      { id: 'history_keep_newest', name: () => t('memory.page.keepNewest'), help: () => t('memory.page.keepNewestHint') },
      { id: 'memory_prompt', name: () => t('memory.scene.prompt'), help: () => t('memory.scene.promptHint') },
      { id: 'memory_combine_prompt', name: () => t('memory.scene.combinePrompt'), help: () => t('memory.scene.combinePromptHint') },
      { id: 'memory_connection', name: () => t('memory.scene.connection') },
      { id: 'memory_max_tokens', name: () => t('memory.scene.maxTokens'), help: () => t('memory.scene.maxTokensHint', { count: 600 }) },
    ],
  },
  regex: {
    title: () => t('settings.index.page.regex'),
    kind: 'regex',
    settings: [
      { id: 'regex.levels', name: () => t('settings.regex.levels'), help: () => t('settings.regex.intro') },
      { id: 'regex.add', name: () => t('settings.regex.add') },
      { id: 'regex.import', name: () => t('settings.regex.importFile'), when: st },
    ],
  },
  appearance: {
    title: () => t('settings.index.page.appearance'),
    kind: 'appearance',
    settings: [
      { id: 'ui.theme', name: () => t('settings.appearance.theme.title'), help: () => t('settings.appearance.theme.about') },
      { id: 'theme.import', name: () => t('settings.appearance.theme.importFile'), when: st },
      { id: 'ui.dialogue_colors', name: () => t('settings.appearance.dialogue.title'), help: () => `${t('settings.appearance.dialogue.on')}. ${t('settings.appearance.dialogue.about')}` },
      { id: 'font.chat', name: () => t('settings.appearance.fonts.chat'), help: fonts },
      { id: 'font.interface', name: () => t('settings.appearance.fonts.interface'), help: fonts },
      { id: 'font.code', name: () => t('settings.appearance.fonts.code'), help: fonts },
      { id: 'ui.custom_css', name: () => t('settings.appearance.css.title'), help: () => t('settings.appearance.css.about') },
    ],
  },
  tabs: {
    title: () => t('settings.index.page.tabs'),
    settings: [
      { id: 'notify', name: () => t('settings.page.replies.title'), help: () => t('settings.page.replies.about') },
      { id: 'notify.desktop', name: () => t('settings.page.replies.notify'), when: (v) => v.notify },
      { id: 'ui.tab_mode', name: () => t('settings.page.tabs.title'), help: () => t('settings.page.tabs.about') },
      { id: 'ui.dialog_click_outside', name: () => t('settings.page.display.outside.title'), help: () => t('settings.page.display.outside.smart') },
      { id: 'window.engine', name: () => t('settings.window.title'), help: () => t('settings.window.about'), when: (v) => v.window && v.admin },
    ],
  },
  keyboard: {
    title: () => t('settings.index.page.keyboard'),
    settings: [
      { id: 'keys.back', name: () => t('settings.page.keys.title'), help: () => t('settings.page.keys.back') },
      { id: 'keys.escape', name: () => t('settings.page.keys.escape'), help: () => 'Esc' /* i18n-ignore: a key */ },
      { id: 'keys.enter', name: () => t('settings.page.keys.enter'), help: () => 'Enter, Shift+Enter' /* i18n-ignore: keys */ },
      { id: 'keys.edit_last', name: () => t('settings.page.keys.editLast'), help: () => t('settings.page.keys.inEmptyBox', { keys: '↑' }) },
      { id: 'keys.swipe', name: () => t('terms.swipe.keyHelp'), help: () => t('settings.page.keys.inEmptyBox', { keys: '← →' }) },
      { id: 'keys.tabs', name: () => t('settings.page.keys.tabs'), help: () => 'Alt+1…9' /* i18n-ignore: keys */ },
      { id: 'keys.close_tab', name: () => t('settings.page.keys.closeTab'), help: () => 'Ctrl+W' /* i18n-ignore: keys */ },
      { id: 'keys.close_all', name: () => t('settings.page.keys.closeAll'), help: () => 'Ctrl+Shift+W' /* i18n-ignore: keys */ },
      { id: 'keys.step_tabs', name: () => t('settings.page.keys.stepTabs'), help: () => 'Ctrl+Tab, Ctrl+Shift+Tab' /* i18n-ignore: keys */ },
      { id: 'keys.search', name: () => t('settings.page.keys.search'), help: () => '/' /* i18n-ignore: a key */ },
      { id: 'keys.save', name: () => t('settings.page.keys.save'), help: () => t('settings.page.keys.inEditor', { keys: 'Ctrl+S' }) },
    ],
  },
  extensions: {
    title: () => t('settings.index.page.extensions'),
    kind: 'extensions',
    settings: [
      { id: 'extensions.install', name: () => t('extensions.install.title'), help: () => t('extensions.about') },
      { id: 'extensions.catalog', name: () => t('extensions.catalog.title'), help: () => t('extensions.catalog.about'), when: admin },
      { id: 'extensions.address', name: () => t('extensions.install.address'), help: () => t('extensions.install.addressAbout'), when: admin },
      { id: 'extensions.files', name: () => t('extensions.install.filesTitle'), help: () => t('extensions.install.about'), when: admin },
      { id: 'extensions.st', name: () => t('extensions.st.title'), help: () => t('extensions.st.about') },
    ],
  },
  characters: {
    title: () => t('settings.index.page.characters'),
    settings: [
      { id: 'library.follow_latest', name: () => t('settings.page.library.followLatest'), help: () => t('settings.page.library.followAbout') },
      { id: 'library.check_interval_days', name: () => t('settings.page.library.checkEvery', { input: '…' }), help: () => t('settings.page.library.checkAbout') },
      { id: 'library.cleanup', name: () => t('settings.page.library.cleanup'), help: () => t('settings.page.library.cleanupAbout') },
    ],
  },
  cleanup: {
    title: () => t('settings.index.page.cleanup'),
    kind: 'cleanup',
    under: 'characters',
    settings: [],
  },
  search: {
    title: () => t('settings.index.page.search'),
    settings: [
      { id: 'search.meaning', name: () => t('settings.page.search.meaning'), help: () => t('settings.page.search.about') },
      { id: 'search.open', name: () => t('settings.page.search.open'), help: () => t('settings.page.search.progress') },
    ],
  },
  files: {
    title: () => t('settings.index.page.files'),
    settings: [
      { id: 'interop.sillytavern', name: () => t('settings.page.sillytavern.toggle'), help: () => t('settings.page.sillytavern.about') },
      { id: 'card_folder', name: () => t('settings.cardFolder.toggle'), help: () => t('settings.cardFolder.about') },
      { id: 'jsonl', name: () => t('settings.jsonl.toggle'), help: () => t('settings.jsonl.about'), when: st },
    ],
  },
  copy: {
    title: () => t('settings.index.page.copy'),
    kind: 'copy',
    settings: [
      { id: 'copy.send', name: () => t('copy.send.title'), help: () => t('copy.intro') },
      { id: 'copy.receive', name: () => t('copy.receive.title'), help: () => t('copy.receive.about') },
    ],
  },
  account: {
    title: () => t('settings.index.page.account'),
    kind: 'devices',
    settings: [
      { id: 'account.logout', name: () => t('settings.page.account.logOut'), help: () => t('settings.page.account.about') },
      { id: 'devices', name: () => t('settings.devices.title'), help: () => t('settings.devices.intro') },
      { id: 'devices.list', name: () => t('settings.devices.unpair'), help: () => t('settings.devices.unpairAbout') },
    ],
  },
  endpoints: {
    title: () => t('settings.index.page.endpoints'),
    kind: 'endpoints',
    settings: [
      { id: 'endpoints.approve', name: () => t('settings.endpoints.address'), help: () => t('settings.endpoints.intro') },
      { id: 'endpoints.media', name: () => t('settings.endpoints.media'), help: () => t('settings.endpoints.mediaIntro') },
    ],
  },
  undo: {
    title: () => t('settings.index.page.undo'),
    settings: [
      { id: 'safe_mode', name: () => t('admin.snapshots.title'), help: () => t('admin.snapshots.about') },
      { id: 'snapshots.take', name: () => t('admin.snapshots.take'), help: () => t('admin.snapshots.takeAbout') },
    ],
  },
  server: {
    title: () => t('settings.index.page.server'),
    kind: 'admin',
    when: (v) => v.admin || v.window || v.remote,
    settings: [
      { id: 'server.change', name: () => t('settings.server.change'), when: (v) => v.window || v.remote },
      { id: 'accounts', name: () => t('admin.accounts.title'), help: () => t('admin.accounts.about'), when: admin },
      { id: 'accounts.add', name: () => t('admin.accounts.addTitle'), when: admin },
      { id: 'jobs', name: () => t('admin.jobs.title'), when: admin },
      { id: 'storage', name: () => t('admin.storage.title'), when: admin },
      { id: 'backups', name: () => t('admin.backups.now'), help: () => t('admin.backups.about'), when: admin },
      { id: 'backups.hourly', name: () => t('admin.backups.hourly'), help: () => t('admin.backups.keepAbout'), when: admin },
      { id: 'backups.daily', name: () => t('admin.backups.daily'), help: () => t('admin.backups.keepAbout'), when: admin },
      { id: 'backups.weekly', name: () => t('admin.backups.weekly'), help: () => t('admin.backups.keepAbout'), when: admin },
      { id: 'backups.max_gb', name: () => t('admin.backups.maxGb'), help: () => t('admin.backups.keepAbout'), when: admin },
      { id: 'archive', name: () => t('tags.archive.title'), help: () => t('tags.archive.about'), when: admin },
    ],
  },
};

function fonts(): string {
  return `${t('settings.appearance.fonts.title')}. ${t('settings.appearance.fonts.about')}`;
}

export const GROUPS: { title: () => string; pages: PageId[] }[] = [
  { title: () => t('settings.index.group.replies'), pages: ['connections', 'replies', 'presets', 'prompt', 'tools'] },
  { title: () => t('settings.index.group.story'), pages: ['personas', 'world_info', 'long_chats', 'memory', 'regex'] },
  { title: () => t('settings.index.group.app'), pages: ['appearance', 'tabs', 'keyboard', 'extensions'] },
  { title: () => t('settings.index.group.library'), pages: ['characters', 'search', 'files', 'copy'] },
  { title: () => t('settings.index.group.account'), pages: ['account', 'endpoints', 'undo', 'server'] },
];

export function isPageId(id: unknown): id is PageId {
  return (PAGE_IDS as readonly unknown[]).includes(id);
}

export function pageShown(id: PageId, v: Viewer): boolean {
  return PAGES[id].when?.(v) ?? true;
}

/** The groups with the pages this person can use. */
export function indexFor(v: Viewer): { title: () => string; pages: PageId[] }[] {
  return GROUPS.map((g) => ({ ...g, pages: g.pages.filter((p) => pageShown(p, v)) })).filter((g) => g.pages.length > 0);
}

/** The page's own tab. */
export function pageTab(id: PageId): TabTarget {
  const kind = PAGES[id].kind;
  return kind ? { kind } : { kind: 'settings_page', page: id };
}

/** The settings page a tab shows, if it shows one. */
export function pageOfTab(tab: TabTarget): PageId | null {
  if (tab.kind === 'settings_page') return isPageId(tab.page) ? tab.page : null;
  return PAGE_IDS.find((id) => PAGES[id].kind === tab.kind) ?? null;
}

export interface Found {
  page: PageId;
  /** Null when the page itself matches. */
  setting: string | null;
  name: string;
  help: string;
}

const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLocaleLowerCase();

/**
 * Pages and settings that hold every word of `query` in their name, help or
 * page name. Matches in the name come first, then in the order of the index.
 */
export function findSettings(query: string, v: Viewer): Found[] {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const inName: Found[] = [];
  const elsewhere: Found[] = [];
  const consider = (f: Found, more: string) => {
    const name = plain(f.name);
    const all = `${name} ${plain(more)}`;
    if (words.every((w) => name.includes(w))) inName.push(f);
    else if (words.every((w) => all.includes(w))) elsewhere.push(f);
  };
  for (const page of indexFor(v).flatMap((g) => g.pages)) {
    const title = PAGES[page].title();
    consider({ page, setting: null, name: title, help: '' }, '');
    for (const s of PAGES[page].settings) {
      if (s.when && !s.when(v)) continue;
      const help = s.help?.() ?? '';
      consider({ page, setting: s.id, name: s.name(), help }, `${help} ${title}`);
    }
  }
  return [...inName, ...elsewhere];
}
