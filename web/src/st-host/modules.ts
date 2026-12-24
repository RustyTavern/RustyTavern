// SPDX-License-Identifier: AGPL-3.0-or-later
// The SillyTavern modules an extension can import, by the path it imports
// them from, and the names each one has (docs/st-extensions.md lists them for
// people). The build writes one small file per path that passes the names on
// from host.ts. `a as b` gives host.ts's `a` the name `b`.

export const MODULES: Record<string, string[]> = {
  'script.js': [
    'animation_duration',
    'animation_easing',
    'baseChatReplace',
    'characters',
    'chat_metadata',
    'depth_prompt_depth_default',
    'depth_prompt_role_default',
    'eventSource',
    'event_types',
    'extension_prompt_types',
    'generateQuietPrompt',
    'getMaxContextSize',
    'is_send_press',
    'main_api',
    'name1',
    'name2',
    'parseMesExamples',
    'saveSettingsDebounced',
    'sendMessageAsUser',
    'substituteParams',
    'systemUserName',
    'system_avatar',
    'this_chid',
    'updateMessageBlock',
  ],
  'scripts/extensions.js': ['extension_settings', 'getContext', 'renderExtensionTemplateAsync', 'saveMetadataDebounced'],
  'scripts/popup.js': ['POPUP_RESULT', 'POPUP_TYPE', 'Popup', 'callGenericPopup', 'fixToastrForDialogs'],
  'scripts/slash-commands.js': ['sendMessageAs', 'sendNarratorMessage'],
  'scripts/slash-commands/SlashCommand.js': ['SlashCommand'],
  'scripts/slash-commands/SlashCommandParser.js': ['SlashCommandParser'],
  'scripts/slash-commands/SlashCommandArgument.js': ['ARGUMENT_TYPE', 'SlashCommandArgument', 'SlashCommandNamedArgument'],
  'scripts/slash-commands/SlashCommandCommonEnumsProvider.js': ['commonEnumProviders', 'enumIcons'],
  'scripts/slash-commands/SlashCommandEnumValue.js': ['SlashCommandEnumValue', 'enumTypes'],
  'scripts/utils.js': ['getCharaFilename', 'isTrueBoolean', 'removeFromArray', 'runAfterAnimation', 'waitUntilCondition'],
  'scripts/group-chats.js': ['getGroupDepthPrompts', 'groups', 'is_group_generating', 'selected_group'],
  'scripts/power-user.js': ['loadMovingUIState', 'persona_description_positions', 'renderStoryString'],
  'scripts/RossAscends-mods.js': ['dragElement'],
  'scripts/openai.js': ['formatWorldInfo', 'getPromptPosition', 'getPromptRole', 'prepareOpenAIMessages', 'setOpenAIMessageExamples', 'setOpenAIMessages'],
  'scripts/world-info.js': [
    'METADATA_KEY',
    'createNewWorldInfo',
    'createWorldInfoEntry',
    'selected_world_info',
    'wi_anchor_position',
    'world_info',
    'world_info_include_names',
    'world_names',
  ],
  'scripts/instruct-mode.js': ['formatInstructModeExamples', 'formatInstructModeSystemPrompt'],
  'scripts/chats.js': ['appendFileContent', 'hideChatMessageRange'],
  'scripts/authors-note.js': ['metadata_keys'],
  'scripts/personas.js': ['user_avatar'],
  'scripts/extensions/regex/engine.js': ['getRegexedString', 'regex_placement', 'runRegexScript'],
  'lib/dialog-polyfill.esm.js': ['dialogPolyfill as default'],
};

/** The file that stands in for a module. */
export function standIn(path: string, names: string[]): string {
  const up = '../'.repeat(path.split('/').length - 1) || './';
  return `export { ${names.join(', ')} } from '${up}host.js';\n`;
}

/** Ids and classes of SillyTavern's page that an island has (page.ts). */
export const ANCHORS = [
  '#extensionsMenu',
  '#extensions_settings',
  '#extensions_settings2',
  '#chat',
  '#movingDivs',
  '#zoomed_avatar_template',
  '#message_template .mes .mes_buttons .extraMesButtons',
  '#message_template .mes .mes_text',
];

/** Events an extension can listen to. */
export const EVENTS = {
  APP_READY: 'app_ready',
  CHAT_CHANGED: 'chat_id_changed',
  MESSAGE_SENT: 'message_sent',
  USER_MESSAGE_RENDERED: 'user_message_rendered',
  MESSAGE_SWIPED: 'message_swiped',
  MESSAGE_RECEIVED: 'message_received',
  CHARACTER_MESSAGE_RENDERED: 'character_message_rendered',
} as const;

/** What `SillyTavern.getContext()` has. */
export const CONTEXT = [
  'chat',
  'chatId',
  'chatMetadata',
  'characters',
  'characterId',
  'groupId',
  'groups',
  'name1',
  'name2',
  'mainApi',
  'extensionSettings',
  'extensionPrompts',
  'eventSource',
  'eventTypes',
  'event_types',
  'powerUserSettings',
  'saveChat',
  'saveMetadata',
  'saveMetadataDebounced',
  'saveSettingsDebounced',
  'setExtensionPrompt',
  'generateQuietPrompt',
  'sendSystemMessage',
  'registerFunctionTool',
  'unregisterFunctionTool',
  'isToolCallingSupported',
  'ToolManager',
  'SlashCommandParser',
  'SlashCommand',
  'SlashCommandArgument',
  'SlashCommandNamedArgument',
  'ARGUMENT_TYPE',
  'callGenericPopup',
  'Popup',
  'POPUP_TYPE',
  'POPUP_RESULT',
  'renderExtensionTemplateAsync',
  'substituteParams',
  'getTokenCountAsync',
  'getCharacterCardFields',
  'getWorldInfoPrompt',
  'getPresetManager',
  'ConnectionManagerRequestService',
  'CONNECT_API_MAP',
  'uuidv4',
];
