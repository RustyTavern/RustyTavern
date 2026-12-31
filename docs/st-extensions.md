# SillyTavern extensions

RustyTavern can run three SillyTavern extensions without changes to their code (EXT-07). Each runs in a sandbox of its own, an "island", with our own stand-ins for the parts of SillyTavern it uses. How the sandbox works is in [extension-sandbox.md](extension-sandbox.md#islands).

| Extension | Version | What works |
|---|---|---|
| [D&D Dice](https://github.com/SillyTavern/Extension-Dice) by Cohee | 2.0.0 | The dice menu, `/roll` (also `/r`), and the tool the model can call |
| [Objective](https://github.com/SillyTavern/Extension-Objective) by Ouoertheo | 1.0.0 | Writing and generating tasks, the current task in the prompt, checking by hand or every few messages, its own prompts, `/taskcheck` |
| [WTracker](https://github.com/bmen25124/SillyTavern-WTracker) by bmen25124 | 0.1.1 | Trackers by button or after each message, editing, making again and deleting them, earlier trackers in the prompt, its own schemas |

These are the only ones that can be installed. They are downloaded from GitHub when an admin installs them, not shipped with RustyTavern.

## Using them

1. **Allow (admin).** Settings, Extensions, "SillyTavern extensions", tick "Allow on this server". It is off until then.
2. **Install (admin).** Press Install. The files come from one fixed commit and each is checked against its hash. The extension's own `auto_update` is ignored: a new version comes with a new RustyTavern.
3. **Turn on (each user).** The switch shows what the extension gets. Nothing runs before you agree.
4. **Open its panel** from the chat menu. The panel holds what the extension would add to SillyTavern's page: its menu entries, its settings and, if it reads the chat, the latest messages with what it adds to them.

A tool that an extension offers is off until you turn it on in Settings, Tools and skills.

## What each one gets

An island cannot reach the API, the app's page or your sign-in. It may still be able to send what it knows to another website (see [the residual risk](extension-sandbox.md#islands)), so it gets only this:

| | Dice | Objective | WTracker |
|---|---|---|---|
| Its own settings, and its own data for the chat | yes | yes | yes |
| Messages of the open chat, and the names in it | no | no | yes |
| The chat's whole prompt: card, persona, lore, summary | no | no | yes |
| Its own data on messages | no | no | yes |
| Names of your connections | no | no | yes |
| Ask the model about the chat, and see the answer | no | yes | no |
| Ask the model with its own text | no | yes | yes |
| Add text to the chat's prompt | no | yes | yes |
| Post a system message | yes | no | no |

An extension without the right to read the chat knows the names only as `{{user}}` and `{{char}}`. The app fills them in.

## Differences from SillyTavern

- **Where things show.** All of it is in the extension's panel. Trackers stand under the messages there and not in the chat itself.
- **Saving.** `saveChat()` saves the extension's own key of `message.extra` and nothing else. Any other change to the chat is undone and refused. Of the settings and the chat's metadata it saves its own key too.
- **Import and export.** Data on messages (`message.extra`) is imported and exported with the chat. Chat metadata of an imported chat, such as Objective's tasks, is there when the extension first opens it; an export for SillyTavern has it as it was imported, without later changes.
- **Messages.** The latest 1,000 are handed over, and the panel shows the last 50.
- **Two devices.** Events for sent and received messages reach the extension on the device that asked for the reply, so a task check or a tracker is made once. When its settings change on another device, the extension starts again with them.
- **A closed page.** The extension runs in the page. While no page is open the chat goes on without it, with the text it added to the prompt last. A call to one of its tools then fails, and the model is told that RustyTavern is not open.
- **The prompt.** The server builds it. An extension can add text at a depth in the chat (`IN_CHAT`) or after a message, and a reply waits at most two seconds for it. Other positions (`IN_PROMPT`, `BEFORE_PROMPT`) add nothing.
- **Private messages in a group.** The prompt an extension reads, or adds to its own request, has only what every member heard. Its text after a message that comes after a private one stays out of the prompt of a member who did not hear that one. Text at a depth goes to every member, also when the extension read a private message in the chat itself.
- **Requests with a connection.** Structured output is asked for in words, so it works on every backend, and depends on how well the model follows it. Streaming is refused.
- **The card, lore and presets** are part of the prompt the server builds. The functions that read them alone answer with empty values.
- **Addresses.** Islands do not start when RustyTavern is opened by an IPv6 address. A name or an IPv4 address works.
- **Speech, images and other extensions** cannot be used from an island.

## What an island has

Tests compare these lists with the code (`web/src/st-host/modules.ts`, `host.test.ts`). A name that is imported but not used by the three extensions fails with an error that names it.

### Modules

| Path | Names |
|---|---|
| `script.js` | `animation_duration`, `animation_easing`, `baseChatReplace`, `characters`, `chat_metadata`, `depth_prompt_depth_default`, `depth_prompt_role_default`, `eventSource`, `event_types`, `extension_prompt_types`, `generateQuietPrompt`, `getMaxContextSize`, `is_send_press`, `main_api`, `name1`, `name2`, `parseMesExamples`, `saveSettingsDebounced`, `sendMessageAsUser`, `substituteParams`, `systemUserName`, `system_avatar`, `this_chid`, `updateMessageBlock` |
| `scripts/extensions.js` | `extension_settings`, `getContext`, `renderExtensionTemplateAsync`, `saveMetadataDebounced` |
| `scripts/popup.js` | `POPUP_RESULT`, `POPUP_TYPE`, `Popup`, `callGenericPopup`, `fixToastrForDialogs` |
| `scripts/slash-commands.js` | `sendMessageAs`, `sendNarratorMessage` |
| `scripts/slash-commands/SlashCommand.js` | `SlashCommand` |
| `scripts/slash-commands/SlashCommandParser.js` | `SlashCommandParser` |
| `scripts/slash-commands/SlashCommandArgument.js` | `ARGUMENT_TYPE`, `SlashCommandArgument`, `SlashCommandNamedArgument` |
| `scripts/slash-commands/SlashCommandCommonEnumsProvider.js` | `commonEnumProviders`, `enumIcons` |
| `scripts/slash-commands/SlashCommandEnumValue.js` | `SlashCommandEnumValue`, `enumTypes` |
| `scripts/utils.js` | `getCharaFilename`, `isTrueBoolean`, `removeFromArray`, `runAfterAnimation`, `waitUntilCondition` |
| `scripts/group-chats.js` | `getGroupDepthPrompts`, `groups`, `is_group_generating`, `selected_group` |
| `scripts/power-user.js` | `loadMovingUIState`, `persona_description_positions`, `renderStoryString` |
| `scripts/RossAscends-mods.js` | `dragElement` |
| `scripts/openai.js` | `formatWorldInfo`, `getPromptPosition`, `getPromptRole`, `prepareOpenAIMessages`, `setOpenAIMessageExamples`, `setOpenAIMessages` |
| `scripts/world-info.js` | `METADATA_KEY`, `createNewWorldInfo`, `createWorldInfoEntry`, `selected_world_info`, `wi_anchor_position`, `world_info`, `world_info_include_names`, `world_names` |
| `scripts/instruct-mode.js` | `formatInstructModeExamples`, `formatInstructModeSystemPrompt` |
| `scripts/chats.js` | `appendFileContent`, `hideChatMessageRange` |
| `scripts/authors-note.js` | `metadata_keys` |
| `scripts/personas.js` | `user_avatar` |
| `scripts/extensions/regex/engine.js` | `getRegexedString`, `regex_placement`, `runRegexScript` |
| `lib/dialog-polyfill.esm.js` | `default` |

### `SillyTavern.getContext()`

`chat`, `chatId`, `chatMetadata`, `characters`, `characterId`, `groupId`, `groups`, `name1`, `name2`, `mainApi`, `extensionSettings`, `extensionPrompts`, `eventSource`, `eventTypes`, `event_types`, `powerUserSettings`, `saveChat`, `saveMetadata`, `saveMetadataDebounced`, `saveSettingsDebounced`, `setExtensionPrompt`, `generateQuietPrompt`, `sendSystemMessage`, `registerFunctionTool`, `unregisterFunctionTool`, `isToolCallingSupported`, `ToolManager`, `SlashCommandParser`, `SlashCommand`, `SlashCommandArgument`, `SlashCommandNamedArgument`, `ARGUMENT_TYPE`, `callGenericPopup`, `Popup`, `POPUP_TYPE`, `POPUP_RESULT`, `renderExtensionTemplateAsync`, `substituteParams`, `getTokenCountAsync`, `getCharacterCardFields`, `getWorldInfoPrompt`, `getPresetManager`, `ConnectionManagerRequestService`, `CONNECT_API_MAP`, `uuidv4`

`SillyTavern.libs` has `DOMPurify`, `Popper` and `droll`. The page also has the globals `$`, `jQuery` and `toastr`.

### Events

`APP_READY`, `CHAT_CHANGED`, `MESSAGE_SENT`, `USER_MESSAGE_RENDERED`, `MESSAGE_SWIPED`, `MESSAGE_RECEIVED`, `CHARACTER_MESSAGE_RENDERED`

`MESSAGE_SWIPED` comes when another reply is asked for, and not when you move between replies.

### Page

`#extensionsMenu`, `#extensions_settings`, `#extensions_settings2`, `#chat`, `#movingDivs`, `#zoomed_avatar_template`, `#message_template .mes .mes_buttons .extraMesButtons`, `#message_template .mes .mes_text`

Drawers (`.inline-drawer`) open and close, and messages have `mesid`, `is_user` and `is_system`.

### Slash commands

A command shows in the app's list with its help and aliases. It takes named arguments (`/roll quiet=true 2d6`) and text. The result is not passed on to a next command.

## For developers of RustyTavern

| Part | Where |
|---|---|
| The three extensions, their commits, hashes and permissions | `crates/rt-ext/src/st.rs` |
| Download, the island page and its files | `crates/rt-server/src/st_compat.rs`, `st_files.rs` |
| Their data, prompt text and tools | `crates/rt-store/src/st_data.rs`, `crates/rt-server/src/st_tools.rs`, `crates/rt-engine/src/prompt/st.rs` |
| The stand-ins, built to `web/dist/st-host/` | `web/src/st-host/` |
| The app's side | `web/src/lib/ext/islands.svelte.ts`, `island.ts`, `islandMethods.ts` |
| Tests with the real extensions, and with hostile code | `e2e/tests/st-extensions.spec.ts`, `st-extensions-sandbox.spec.ts` |

To move an extension to a new version: change its commit and hashes, read what changed in its code, run the end-to-end tests, and update the table at the top.

The stand-ins are written from how the three extensions call SillyTavern. They have no code of SillyTavern's.
