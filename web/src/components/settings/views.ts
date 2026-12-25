// SPDX-License-Identifier: AGPL-3.0-or-later
// The component of each settings page, loaded when it is first shown.

import type { Component } from 'svelte';
import type { PageId } from '../../lib/settings/pages';

/** Pages that work while they are shown take `active`; the others ignore it. */
type View = Component<{ active?: boolean }>;

const LOAD: Record<PageId, () => Promise<{ default: Component<any> }>> = {
  connections: () => import('../pages/ConnectionsPage.svelte'),
  replies: () => import('./GenerationPage.svelte'),
  presets: () => import('./PresetsPage.svelte'),
  prompt: () => import('./PromptFormatPage.svelte'),
  tools: () => import('./ToolsPage.svelte'),
  personas: () => import('./PersonasPage.svelte'),
  world_info: () => import('./WorldInfoPage.svelte'),
  long_chats: () => import('./SummariesPage.svelte'),
  memory: () => import('./MemoryPage.svelte'),
  regex: () => import('./RegexPage.svelte'),
  appearance: () => import('./AppearancePage.svelte'),
  tabs: () => import('./TabsPage.svelte'),
  keyboard: () => import('./KeyboardPage.svelte'),
  extensions: () => import('./ExtensionsPage.svelte'),
  characters: () => import('./CharactersPage.svelte'),
  cleanup: () => import('../pages/CleanupPage.svelte'),
  search: () => import('./SearchSettingsPage.svelte'),
  files: () => import('./FilesPage.svelte'),
  copy: () => import('../pages/CopyPage.svelte'),
  account: () => import('./AccountPage.svelte'),
  endpoints: () => import('../pages/EndpointsPage.svelte'),
  undo: () => import('./UndoPage.svelte'),
  server: () => import('./ServerPage.svelte'),
};

export const loadView = async (page: PageId): Promise<View> => (await LOAD[page]()).default;
