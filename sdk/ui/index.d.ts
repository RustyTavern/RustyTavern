// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * Types for RustyTavern UI extensions, SDK 0.1. Before 1.0 a minor version
 * may break extensions. The guide is docs/extensions.md.
 *
 * An extension's module exports one function. It is called once per page
 * with everything the extension can use:
 *
 *     export default function activate(rt) { ... }
 *
 * Every call that reaches the app or the server returns a promise and
 * rejects with an {@link ExtensionError} when it is refused.
 */
export type Activate = (rt: RustyTavern) => void | Promise<void>;

export interface RustyTavern {
  readonly extension: { readonly id: string; readonly version: string };
  /** The SDK version of this RustyTavern, such as `0.1.4`. */
  readonly sdk: string;
  readonly ui: Ui;
  /** Needs `storage`. */
  readonly storage: Storage;
  readonly chat: ChatApi;
  /** For an extension with a part that runs in the server. */
  readonly server: ServerPart;
  /** Needs `characters:create`. */
  readonly characters: Characters;
  /** Needs `generate`. */
  readonly model: ModelApi;
}

export interface ExtensionError extends Error {
  /**
   * `not_granted`, `rate_limited`, `bad_params`, `too_large`, `conflict`,
   * `offline`, or a code of the server's API such as `storage_full`.
   */
  code: string;
  /** For `conflict`: the revision the record has now. */
  currentRev?: number;
}

// ---- interface -------------------------------------------------------------

export interface Ui {
  /** Shows a short note with the extension's name. */
  toast(text: string): Promise<void>;
  /**
   * Adds a panel, opened from the chat menu and from Settings, Extensions.
   * With `library` the character library has a button for it too (SDK 0.1.2).
   * Needs `ui:panel`.
   */
  panel(options: { id: string; title: string; library?: boolean }): Panel;
  /** Adds a button to every message. Needs `ui:message-action`. */
  messageAction(options: MessageAction): Promise<void>;
  /** Draws something under messages. Needs `ui:message-renderer` and `chat:read`. */
  messageRenderer(renderer: MessageRenderer): Promise<void>;
  /** Adds a command to the message box. Needs `ui:slash-command`. */
  slashCommand(options: SlashCommand): Promise<void>;
}

export interface Panel {
  /** Replaces what the panel shows. */
  render(view: ViewNode[]): Promise<void>;
}

/**
 * Draws something under the text of messages.
 *
 * A chat can be thousands of messages long, and only the ones near the
 * screen exist. So a message is mounted when it comes into view and
 * unmounted when it leaves, as often as the user scrolls past it:
 *
 *     mount, then update any number of times, then unmount
 *
 * The app may do that at any moment, for example when a tab is hidden, and
 * nothing is called when the page closes. `mount` must therefore be able to
 * draw a message from `slot.message` and stored data alone. Keep nothing in
 * a slot that you cannot build again.
 *
 * Needs the SDK 0.1.1: write `"sdk": "^0.1.1"` in the manifest.
 */
export interface MessageRenderer {
  id: string;
  /** The message came into view. Draw nothing to leave it as it is. */
  mount(slot: MessageSlot): void | Promise<void>;
  /**
   * `slot.message` changed: edited, another alternate reply, hidden, a
   * renamed or switched persona, or more text while it is written, a few times per second at most. What was drawn
   * stays until the next `render`. Without this function `mount` is called
   * again.
   */
  update?(slot: MessageSlot): void | Promise<void>;
  /** The message left view. Stop timers and forget the slot. */
  unmount?(slot: MessageSlot): void | Promise<void>;
}

/** One message in view, for one renderer. The same object in every call. */
export interface MessageSlot {
  readonly chatId: number;
  /** The message as it is now. */
  readonly message: ChatMessage;
  /** `false` once the message left view. */
  readonly mounted: boolean;
  /**
   * Replaces what is under the message; `[]` removes it. At most 200 nodes.
   * Can be called at any time while mounted, and does nothing afterwards.
   */
  render(view: ViewNode[]): Promise<void>;
}

export interface MessageAction {
  id: string;
  label: string;
  icon?: Icon;
  /** `message` is `null` without the permission `chat:read`. */
  run(pressed: { chatId: number; messageId: number; message: ChatMessage | null }): void | Promise<void>;
}

export interface SlashCommand {
  /** Lowercase letters, digits and `-`, without the slash. */
  name: string;
  /** One line for the command list. */
  help: string;
  /** Whether text after the name is refused (the default), allowed or needed. */
  arg?: 'none' | 'optional' | 'required';
  /** What that text is, such as `number`, for the command list. */
  argName?: string;
  /** An error thrown here is shown at the message box. */
  run(arg: string, chat: { chatId: number }): void | Promise<void>;
}

export type Icon = 'extension' | 'edit' | 'copy' | 'lore' | 'reroll' | 'show' | 'summary' | 'tags' | 'search' | 'image' | 'info';

/**
 * What a panel or a message renderer shows. The app draws it, so it follows the user's theme and
 * works on a phone. Text is always plain text.
 *
 * `key` keeps a control the same one when things around it change; without
 * it, its place in the view does.
 */
export type ViewNode =
  | { type: 'heading'; text: string }
  | { type: 'text'; text: string; tone?: 'normal' | 'muted' | 'error' }
  | { type: 'badge'; text: string; tone?: 'normal' | 'warn' | 'error' }
  | { type: 'section'; title?: string; children: ViewNode[] }
  | { type: 'row'; children: ViewNode[] }
  | { type: 'list'; items: { title: string; text?: string; children?: ViewNode[] }[] }
  | { type: 'button'; key?: string; label: string; tone?: 'normal' | 'primary' | 'danger'; disabled?: boolean; onClick: () => void | Promise<void> }
  | { type: 'toggle'; key?: string; label: string; value: boolean; disabled?: boolean; onChange: (value: boolean) => void | Promise<void> }
  | { type: 'slider'; key?: string; label: string; value: number; min: number; max: number; step?: number; disabled?: boolean; onChange: (value: number) => void | Promise<void> }
  /**
   * `onChange` runs when the user leaves the box or presses Enter. With
   * `live` it also runs when they stop typing for a moment, so a closed tab
   * loses nothing. `rows` is the height of a `multiline` box, 2 to 30. Both
   * are from SDK 0.1.2.
   */
  | { type: 'input'; key?: string; label: string; value: string; placeholder?: string; multiline?: boolean; rows?: number; live?: boolean; disabled?: boolean; onChange: (value: string) => void | Promise<void> }
  | { type: 'select'; key?: string; label: string; value: string; options: { value: string; label: string }[]; disabled?: boolean; onChange: (value: string) => void | Promise<void> };

// ---- storage ---------------------------------------------------------------

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

/**
 * The extension's own data for this user, saved on the server. Limits are in
 * docs/extension-storage.md.
 *
 * A write is based on what the extension last read or wrote. If another tab
 * or device changed the record since, it rejects with `conflict` and saves
 * nothing: read it again and decide.
 */
export interface Storage {
  /** The value, or `null` when the key is not set. */
  get(key: string): Promise<Json>;
  /** Every value whose key starts with `prefix`. */
  list(prefix?: string): Promise<Record<string, Json>>;
  set(key: string, value: Json, options?: { expiresInSeconds?: number }): Promise<void>;
  delete(key: string): Promise<void>;
  /**
   * Called when a value or a document changed, also by this extension's own
   * writes. Returns a function that stops it.
   */
  onChange(fn: (change: { collection?: string; key: string }) => void): () => void;
  readonly docs: Documents;
}

/** Records to search, in named collections. */
export interface Documents {
  get(collection: string, key: string): Promise<StoredDocument | null>;
  /** A page in key order. Pass `next` as `after` until it is `null`. */
  page(collection: string, options?: { after?: string; limit?: number }): Promise<{ docs: StoredDocument[]; next: string | null }>;
  put(collection: string, key: string, doc: DocumentContent): Promise<void>;
  delete(collection: string, key: string): Promise<void>;
  /** By words or by vector. Best match first. */
  search(collection: string, query: ({ text: string } | { vector: number[] }) & { limit?: number }): Promise<SearchHit[]>;
}

export interface DocumentContent {
  text?: string;
  vector?: number[];
  meta?: Json;
}

export interface StoredDocument {
  key: string;
  text: string | null;
  meta: Json;
  /** Only from `get`. */
  vector?: number[] | null;
}

export interface SearchHit {
  key: string;
  meta: Json;
  snippet: string;
  score: number | null;
}

// ---- the chat --------------------------------------------------------------

/** Works on chats that are on screen, or the last one that was. */
export interface ChatApi {
  /** The chat the user is in, or `null`. Needs `chat:read`. */
  current(): Promise<{ id: number; title: string; characters: string[] } | null>;
  /** Messages of the branch shown, oldest first. Needs `chat:read`. */
  history(options?: { chatId?: number; from?: number; dir?: 'before' | 'after'; limit?: number }): Promise<HistoryPage>;
  /** Adds a message at the end and asks for no reply. Needs `chat:write`. */
  send(text: string, options?: { chatId?: number; as?: 'user' | 'narrator' | 'system' }): Promise<void>;
  /** Replaces a message's text; the old text stays in its versions. Needs `chat:write`. */
  edit(message: { id: number; rev: number }, text: string): Promise<void>;
  /** Called when the user goes to another chat. Needs `chat:read`. */
  onOpen(fn: (chat: { chatId: number | null }) => void): () => void;
  /** Called when the messages of a chat on screen change, or the names in them. Needs `chat:read`. */
  onChange(fn: (change: { chatId: number }) => void): () => void;
}

export interface HistoryPage {
  messages: ChatMessage[];
  /** Pass as `from` with `dir: 'before'` for older messages. */
  prev: number | null;
  /** Pass as `from` with `dir: 'after'` for newer ones. */
  next: number | null;
}

export interface ChatMessage {
  id: number;
  rev: number;
  author: 'user' | 'character' | 'narrator' | 'system';
  name: string;
  /**
   * The text as stored, with `{{user}}` and `{{char}}` in it. Start from
   * this one for `chat.edit`, so the variables stay.
   */
  text: string;
  /**
   * The text as the chat shows it, with the names filled in. Use this one to
   * draw, count or search, and to send to a model. SDK 0.1.4.
   */
  shown: string;
  /** Left out of prompts. */
  hidden: boolean;
  /** Still being written. */
  writing: boolean;
}

// ---- its server part -------------------------------------------------------

export interface ServerPart {
  /**
   * Calls the extension's own server part with the event `route` and returns
   * its answer. Rejects with `extension_failed`, and the message the server
   * part gave when it refused. With `chat:read` the open chat goes along
   * unless `chatId` names another one on screen. It gets 30 seconds.
   *
   * `name` is lowercase letters, digits and `-`.
   */
  call(name: string, input?: Json, options?: { chatId?: number }): Promise<any>;
}

// ---- characters ------------------------------------------------------------

/** SDK 0.1.2. */
export interface Characters {
  /**
   * Hands a finished card to the user, who can add a picture, put the
   * character in the library or download it as a PNG card (V3). Resolves to
   * what they did, or `null` when they closed the question. Only works while
   * something the user pressed is running; otherwise it rejects with
   * `not_pressed`.
   *
   * With a `key` (SDK 0.1.3) the app remembers which character the user made
   * from this card. The same key again offers to update that character, with
   * the answer `updated`; fields you leave out stay as they are in it. A key
   * is yours alone, up to 200 characters: use the id of the draft.
   */
  save(card: CharacterCard, options?: { key?: string }): Promise<'added' | 'updated' | 'downloaded' | null>;
}

/** The text of a character card, named as in the card format. */
export interface CharacterCard {
  name: string;
  description?: string;
  personality?: string;
  scenario?: string;
  first_mes?: string;
  mes_example?: string;
  alternate_greetings?: string[];
  creator_notes?: string;
  system_prompt?: string;
  post_history_instructions?: string;
  tags?: string[];
  creator?: string;
  character_version?: string;
}

// ---- the model -------------------------------------------------------------

/**
 * Requests to the user's model. They run on the server behind chat replies,
 * and go on when the tab closes. A result waits until the extension marks it
 * as used, for 30 days at most: call `list` at the start to pick up what
 * finished meanwhile. At most 4 requests can wait at a time.
 */
export interface ModelApi {
  /**
   * About how many tokens a text is, by the same guess the app shows
   * elsewhere. Asks nobody and needs no permission. SDK 0.1.2.
   */
  estimateTokens(text: string): number;
  ask(request: ModelRequest): Promise<ModelJob>;
  /** Resolves when the job has ended, whatever its status. */
  wait(id: number): Promise<ModelJob>;
  /** Jobs whose result was not marked as used, newest first. */
  list(): Promise<ModelJob[]>;
  cancel(id: number): Promise<void>;
  used(id: number): Promise<void>;
}

export interface ModelRequest {
  messages: { role: 'system' | 'user' | 'assistant'; content: string }[];
  /** The chat whose model and settings are used. */
  chatId?: number;
  /** `chat` puts the chat's normal prompt first. Needs `chatId` and `chat:read`. */
  context?: 'none' | 'chat';
  maxTokens?: number;
  /** What the queue shows after the extension's name. */
  label?: string;
  /** Nobody is waiting for it, so it also runs behind everything else. */
  background?: boolean;
}

export interface ModelJob {
  id: number;
  chatId: number | null;
  status: 'queued' | 'running' | 'waiting' | 'done' | 'error' | 'cancelled' | 'interrupted';
  text: string;
  error: string | null;
  /** The label it was asked with. */
  label: string;
}
