// SPDX-License-Identifier: AGPL-3.0-or-later
// `SillyTavern.getContext()`: one object whose fields are always current,
// because extensions keep it (CONTEXT in modules.ts lists them).

import * as commands from './commands';
import * as model from './model';
import { renderExtensionTemplateAsync } from './page';
import { POPUP_RESULT, POPUP_TYPE, Popup, callGenericPopup } from './popup';
import { send } from './port';
import * as rest from './rest';
import * as save from './save';
import * as s from './state';

/** The card is part of the prompt the server builds, and not handed out. */
const NO_CARD = { system: '', mesExamples: '', description: '', personality: '', persona: '', scenario: '', jailbreak: '', version: '', charDepthPrompt: '', creatorNotes: '' };
const NO_LORE = { worldInfoString: '', worldInfoBefore: '', worldInfoAfter: '', worldInfoExamples: [], worldInfoDepth: [], anBefore: [], anAfter: [] };

const uuidv4 = () => {
  // crypto.randomUUID is only there on HTTPS and localhost.
  const b = crypto.getRandomValues(new Uint8Array(16));
  b[6] = (b[6]! & 0x0f) | 0x40;
  b[8] = (b[8]! & 0x3f) | 0x80;
  const hex = [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
  return hex.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, '$1-$2-$3-$4-$5');
};

const isToolCallingSupported = () => true;

const context = {
  chat: s.chat,
  get chatId() {
    return s.chatId;
  },
  get chatMetadata() {
    return s.chat_metadata;
  },
  characters: s.characters,
  characterId: s.this_chid,
  get groupId() {
    return s.selected_group;
  },
  groups: s.groups,
  get name1() {
    return s.name1;
  },
  get name2() {
    return s.name2;
  },
  mainApi: rest.main_api,
  extensionSettings: s.extension_settings,
  extensionPrompts: s.extension_prompts,
  eventSource: s.eventSource,
  eventTypes: s.event_types,
  event_types: s.event_types,
  powerUserSettings: { persona_description: '', persona_description_position: rest.persona_description_positions.NONE, prefer_character_prompt: true },
  saveChat: save.saveChat,
  saveMetadata: save.saveMetadata,
  saveMetadataDebounced: save.saveMetadataDebounced,
  saveSettingsDebounced: save.saveSettingsDebounced,
  setExtensionPrompt: save.setExtensionPrompt,
  generateQuietPrompt: model.generateQuietPrompt,
  sendSystemMessage: (_type: string, text: string) => send('st.system', { text }),
  registerFunctionTool: commands.registerFunctionTool,
  unregisterFunctionTool: commands.unregisterFunctionTool,
  isToolCallingSupported,
  ToolManager: { isToolCallingSupported },
  SlashCommandParser: commands.SlashCommandParser,
  SlashCommand: commands.SlashCommand,
  SlashCommandArgument: commands.SlashCommandArgument,
  SlashCommandNamedArgument: commands.SlashCommandNamedArgument,
  ARGUMENT_TYPE: commands.ARGUMENT_TYPE,
  callGenericPopup,
  Popup,
  POPUP_TYPE,
  POPUP_RESULT,
  renderExtensionTemplateAsync,
  substituteParams: rest.substituteParams,
  getTokenCountAsync: (text: string) => Promise.resolve(Math.ceil(String(text).length / 4)),
  getCharacterCardFields: () => ({ ...NO_CARD }),
  getWorldInfoPrompt: () => Promise.resolve(structuredClone(NO_LORE)),
  /** Presets are not handed out; the server uses the connection's own. */
  getPresetManager: () => ({ getCompletionPresetByName: () => undefined, getSelectedPresetName: () => '' }),
  ConnectionManagerRequestService: model.ConnectionManagerRequestService,
  CONNECT_API_MAP: model.CONNECT_API_MAP,
  uuidv4,
};

export const getContext = () => context;
