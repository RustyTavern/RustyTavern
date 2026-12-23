// SPDX-License-Identifier: AGPL-3.0-or-later
// Small helpers, values extensions read, and names they import but do not
// call. A call to one of those fails with a clear error, so an extension
// that needs more than this is noticed.

import { fault } from './port';
import * as s from './state';

const missing =
  (name: string) =>
  (): never => {
    throw fault(`RustyTavern has no ${name}`);
  };

export const sendMessageAsUser = missing('sendMessageAsUser');
export const updateMessageBlock = missing('updateMessageBlock');
export const sendMessageAs = missing('sendMessageAs');
export const sendNarratorMessage = missing('sendNarratorMessage');
export const createNewWorldInfo = missing('createNewWorldInfo');
export const createWorldInfoEntry = missing('createWorldInfoEntry');
export const hideChatMessageRange = missing('hideChatMessageRange');
export const runRegexScript = missing('runRegexScript');
export const renderStoryString = missing('renderStoryString');
export const formatInstructModeSystemPrompt = missing('formatInstructModeSystemPrompt');
export const formatWorldInfo = missing('formatWorldInfo');
export const getCharaFilename = missing('getCharaFilename');

// ---- text ------------------------------------------------------------------

export function substituteParams(text: string): string {
  return String(text ?? '')
    .replace(/{{user}}/gi, () => s.name1)
    .replace(/{{char}}/gi, () => s.name2)
    .replace(/{{lastGenerationType}}/gi, () => s.lastType);
}
export const baseChatReplace = substituteParams;
/** The user's regex scripts run on the server, when it builds the prompt. */
export const getRegexedString = (text: string) => text;
export const appendFileContent = (_: unknown, text: string) => Promise.resolve(text);

// ---- parts of a prompt that the server adds itself --------------------------

const none = () => [];
export const parseMesExamples = none;
export const setOpenAIMessageExamples = none;
export const formatInstructModeExamples = none;
export const getGroupDepthPrompts = none;
/** The server fits prompts to the real size. */
export const getMaxContextSize = () => Number.MAX_SAFE_INTEGER;
export const getPromptRole = (role: number) => ['system', 'user', 'assistant'][role] ?? 'system';
export const getPromptPosition = (position: number) => (position === 2 ? 'start' : position === 0 ? 'end' : false);

// ---- values ----------------------------------------------------------------

/** No animations: they stand still while the island is hidden. */
export const animation_duration = 0;
export const animation_easing = 'linear';
export const main_api = 'openai';
export const systemUserName = 'System';
export const system_avatar = '';
export const user_avatar = '';
export const depth_prompt_depth_default = 4;
export const depth_prompt_role_default = 'system';
export const persona_description_positions = { IN_PROMPT: 0, AFTER_CHAR: 1, TOP_AN: 2, BOTTOM_AN: 3, AT_DEPTH: 4, NONE: 9 };
export const regex_placement = { MD_DISPLAY: 0, USER_INPUT: 1, AI_OUTPUT: 2, SLASH_COMMAND: 3, WORLD_INFO: 5, REASONING: 6 };
export const wi_anchor_position = { before: 0, after: 1 };
export const METADATA_KEY = 'world_info';
export const metadata_keys = { prompt: 'note_prompt', interval: 'note_interval', depth: 'note_depth', position: 'note_position', role: 'note_role' };
export const selected_world_info: string[] = [];
export const world_names: string[] = [];
export const world_info = {};
export const world_info_include_names = false;

// ---- helpers ---------------------------------------------------------------

export const isTrueBoolean = (v: unknown) => ['on', 'true', '1'].includes(String(v).trim().toLowerCase());

export function waitUntilCondition(condition: () => boolean, timeout = 1000, interval = 100): Promise<void> {
  return new Promise((resolve, reject) => {
    const end = Date.now() + timeout;
    const check = () => {
      if (condition()) resolve();
      else if (Date.now() >= end) reject(fault('Timed out waiting for condition to be true'));
      else setTimeout(check, interval);
    };
    check();
  });
}

export function removeFromArray<T>(list: T[], item: T): boolean {
  const i = list.indexOf(item);
  if (i >= 0) list.splice(i, 1);
  return i >= 0;
}

export const runAfterAnimation = (_: unknown, fn: () => void) => void setTimeout(fn, 0);
/** What floats in SillyTavern is part of the island's page, so it does not move. */
export const dragElement = () => undefined;
export const loadMovingUIState = () => undefined;
export const fixToastrForDialogs = () => undefined;
export const dialogPolyfill = { registerDialog: () => undefined };
