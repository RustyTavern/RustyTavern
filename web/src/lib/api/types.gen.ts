// SPDX-License-Identifier: AGPL-3.0-or-later
// Generated from crates/rt-client/src/api/. Do not edit by hand:
// run `RT_BLESS=1 cargo test -p rt-client typescript` instead.

export type Scope = string;

export type ErrorCode = "admin_only" | "admin_required" | "auth_required" | "backend_error" | "backend_bad_response" | "backend_unknown" | "backend_unreachable" | "bad_image" | "bad_login" | "card_too_large" | "conflict" | "copy_code_invalid" | "copy_unreachable" | "csrf" | "embedder_unavailable" | "endpoint_forbidden" | "endpoint_internal" | "endpoint_not_approved" | "endpoint_unresolved" | "extension_download" | "extension_refused" | "extension_failed" | "inbox_full" | "inbox_token_invalid" | "inbox_token_required" | "internal" | "invalid" | "host_not_allowed" | "mcp_failed" | "module_off" | "not_found" | "op_reused" | "pair_code_expired" | "pair_code_invalid" | "pair_code_used" | "proxy_untrusted" | "source_failed" | "source_not_a_card" | "source_not_found" | "source_rate_limited" | "source_too_large" | "storage_full" | "unavailable";

export type Outcome = "not_applied" | "may_have_run";

export type ApiErrorBody = { 
/**
 * Stable code to switch on, one of [`ErrorCode`]. Kept a string so a
 * client still reads codes a newer server added.
 */
error: string, 
/**
 * A sentence a person can act on.
 */
message: string, outcome: Outcome, current_rev?: number, current?: unknown, details?: Record<string, unknown>, };

export type Login = { handle: string, password: string, };

export type Me = { id: number, handle: string, admin: boolean, };

export type CharacterPlace = { character_id: number, 
/**
 * The revision of the character's collections, apart from the card's.
 */
place_rev: number, collection_ids: Array<number>, };

export type CharacterShelves = { collections: Array<Shelf>, places: Array<CharacterPlace>, };

export type CharacterAt = { id: number, 
/**
 * The character's `place_rev`.
 */
base_rev: number, };

export type CollectCharacters = { op_id: string, characters: Array<CharacterAt>, collection_id: number, 
/**
 * `false` takes them out of the collection.
 */
add: boolean, };

export type CharacterPlaces = { places: Array<CharacterPlace>, };

export type CharacterNote = { text: string, rev: number, };

export type SetCharacterNote = { op_id: string, base_rev: number, text: string, };

export type CharacterNoteEvent = { character_id: number, rev: number, };

export type Shelf = { id: number, name: string, rev: number, };

export type IndexChat = { id: number, kind: ChatKind, title: string, rev: number, updated_at: number, 
/**
 * Character ids; their names are in `ChatIndex.names`.
 */
member_ids: Array<number>, message_count: number, last_preview: string | null, 
/**
 * The revision of the chat's folder and collections, apart from `rev`.
 */
place_rev: number, folder_id: number | null, collection_ids: Array<number>, };

export type ChatIndex = { chats: Array<IndexChat>, 
/**
 * The name of each character in a chat, by id.
 */
names: { [key in number]: string }, folders: Array<Shelf>, collections: Array<Shelf>, };

export type CreateShelf = { op_id: string, name: string, };

export type RenameShelf = { op_id: string, name: string, base_rev: number, };

export type ChatAt = { id: number, 
/**
 * `place_rev` to organize a chat, `rev` to trash it.
 */
base_rev: number, };

export type PlaceChange = { "op": "move", folder_id: number | null, } | { "op": "collect", collection_id: number, } | { "op": "uncollect", collection_id: number, };

export type OrganizeChats = { op_id: string, chats: Array<ChatAt>, change: PlaceChange, };

export type TrashChats = { op_id: string, chats: Array<ChatAt>, };

export type ChatPlace = { chat_id: number, place_rev: number, folder_id: number | null, collection_ids: Array<number>, };

export type ChatPlaces = { places: Array<ChatPlace>, };

export type ShelfOp = "created" | "renamed";

export type ShelfEvent = { op: ShelfOp, shelf: Shelf, };

export type ChatKind = "solo" | "group";

export type ChatSummary = { id: number, kind: ChatKind, group_id: number | null, title: string, rev: number, created_at: number, updated_at: number, members: Array<string>, 
/**
 * Character ids, in the same order as `members`.
 */
member_ids: Array<number>, message_count: number, last_preview: string | null, };

export type Member = { character_id: number, 
/**
 * The pinned card version; `null` follows the character's latest.
 */
card_version_id: number | null, 
/**
 * The character's latest version. When it differs from the pin, a
 * newer version is available for this chat.
 */
current_version_id: number | null, name: string, position: number, muted: boolean, talk_weight: number, 
/**
 * Card text goes into the prompt even when this member is not speaking.
 */
include_card: boolean, 
/**
 * What this member knows of the chat when they speak.
 */
history: MemberHistory, joined_at_message_id: number | null, left_at_message_id: number | null, };

export type MemberHistory = "all" | "present" | "summary";

export type AuthorKind = "user" | "character" | "system" | "narrator";

export type MessageStatus = "draft" | "queued" | "streaming" | "complete" | "interrupted" | "error";

export type PartKind = "text" | "reasoning" | "tool_call" | "tool_result" | "image";

export type Part = { kind: PartKind, content: string, };

export type Message = { id: number, chat_id: number, parent_id: number | null, author_kind: AuthorKind, author_id: number | null, author_name: string, hidden: boolean, 
/**
 * The characters who hear it, when the user picked some of a group.
 * Absent when everybody does.
 */
heard_by?: Array<number>, status: MessageStatus, active_swipe: number, swipe_count: number, parts: Array<Part>, rev: number, created_at: number, extra?: unknown, 
/**
 * Live messages with the same parent (branches), this one included.
 */
siblings: number, sibling_index: number, 
/**
 * Lore entries in the prompt of the active swipe. Absent when that was
 * not recorded (older replies, hand-written messages).
 */
lore_count?: number, 
/**
 * Earlier versions of the active swipe kept by edits. Absent when it
 * was never edited.
 */
version_count?: number, 
/**
 * In the trash. Absent for live messages.
 */
trashed?: boolean, };

export type HistoryPage = { messages: Array<Message>, 
/**
 * Older messages exist: ask with `dir=before` and this `from`.
 */
prev: number | null, 
/**
 * Newer messages exist: ask with `dir=after` and this `from`.
 */
next: number | null, 
/**
 * The chat's revision. It differs between two pages when the chat
 * changed in between.
 */
rev: number, };

export type SearchHit = { chat_id: number, chat_title: string, message_id: number, swipe_index: number, 
/**
 * Whether this swipe is the one shown.
 */
active: boolean, author_kind: AuthorKind, author_name: string, created_at: number, snippet: string, 
/**
 * Whether the message is in the trash.
 */
trashed: boolean, 
/**
 * How close in meaning, 0 to 1. Only for a search by meaning.
 */
score?: number, };

export type SearchPage = { results: Array<SearchHit>, 
/**
 * The `offset` of the next page. `null` when this is the last one.
 */
next_offset: number | null, };

export type ChatView = { id: number, kind: ChatKind, group_id: number | null, title: string, rev: number, head_message_id: number | null, created_at: number, updated_at: number, members: Array<Member>, 
/**
 * What `{{user}}` stands for in the messages: the persona's name.
 */
user_name: string, messages: Array<Message>, 
/**
 * Older messages exist on the path.
 */
has_more: boolean, };

export type TreeNode = { id: number, parent_id: number | null, author_kind: AuthorKind, author_name: string, preview: string, created_at: number, deleted: boolean, };

export type Created = { chat_id: number, rev: number, };

export type Changed = { chat_rev: number, message: Message, };

export type CreateChat = { op_id: string, character_id: number, title?: string, };

export type RenameChat = { op_id: string, title: string, base_rev: number, };

export type SendAs = "user" | "system" | "narrator" | "character";

export type SendMessage = { op_id: string, text: string, 
/**
 * Reply to this message instead of the head (starts a branch).
 */
parent_id?: number, send_as?: SendAs, persona_id?: number, 
/**
 * With `send_as: character`: which member writes it.
 */
character_id?: number, 
/**
 * Hashes from `POST /api/attachments`, shown after the text.
 */
images?: Array<string>, 
/**
 * In a group chat, the members who hear it; empty for everybody.
 */
heard_by?: Array<number>, };

export type Attachment = { hash: string, mime: string, width: number, height: number, size: number, };

export type DeleteItem = { id: number, base_rev: number, };

export type DeleteMessages = { op_id: string, items: Array<DeleteItem>, };

export type RestoreMessages = { op_id: string, ids: Array<number>, };

export type MoveHead = { op_id: string, message_id: number, 
/**
 * Stop at this message instead of following its newest descendants.
 */
exact: boolean, };

export type EditMessage = { op_id: string, base_rev: number, swipe?: number, text?: string, reasoning?: string, hidden?: boolean, 
/**
 * In a group chat, who hears it from now on; empty for everybody.
 */
heard_by?: Array<number>, };

export type SwipeOp = { op_id: string, base_rev: number, index: number, };

export type AddSwipe = { op_id: string, text: string, };

export type SwipesRemoved = { chat_rev: number, message: Message, removed: Array<number>, };

export type RestoreSwipes = { op_id: string, base_rev: number, ids: Array<number>, };

export type SwipeItem = { index: number, 
/**
 * The start of its text.
 */
preview: string, 
/**
 * The text goes on after the preview.
 */
truncated: boolean, images: number, };

export type RemovedSwipe = { id: number, preview: string, removed_at: number, };

export type SwipeList = { rev: number, active: number, swipes: Array<SwipeItem>, removed: Array<RemovedSwipe>, };

export type ChatChange = { "op": "created", from_chat?: number, } | { "op": "renamed", title: string, } | { "op": "message_added", message: Message, } | { "op": "message_changed", message: Message, } | { "op": "messages_deleted", ids: Array<number>, } | { "op": "messages_restored", ids: Array<number>, } | { "op": "head_moved" } | { "op": "members_changed", members: Array<Member>, };

export type ChatEventPayload = { chat_id: number, head: number | null, } & ({ "op": "created", from_chat?: number, } | { "op": "renamed", title: string, } | { "op": "message_added", message: Message, } | { "op": "message_changed", message: Message, } | { "op": "messages_deleted", ids: Array<number>, } | { "op": "messages_restored", ids: Array<number>, } | { "op": "head_moved" } | { "op": "members_changed", members: Array<Member>, });

export type GroupGreeting = { "mode": "every" } | { "mode": "member", character_id: number, } | { "mode": "written", texts: Array<string>, };

export type CreateGroup = { op_id: string, character_ids: Array<number>, title?: string, 
/**
 * How the chat opens; every member greets by default.
 */
greeting?: GroupGreeting, };

export type SetGroupGreeting = { op_id: string, 
/**
 * The chat's revision.
 */
base_rev: number, greeting: GroupGreeting, };

export type MemberOp = { op_id: string, 
/**
 * The chat's revision.
 */
base_rev: number, character_id: number, muted?: boolean, talk_weight?: number, include_card?: boolean, position?: number, history?: MemberHistory, };

export type Rev = { rev: number, };

export type PinMember = { op_id: string, 
/**
 * The chat's revision.
 */
base_rev: number, character_id: number, version_id: number | null, };

export type InboxItem = { id: number, url: string, kind: string, remote_id: string, 
/**
 * `queued`, `importing`, `imported`, `existing` or `failed`.
 */
status: string, character_id: number | null, message: string | null, created_at: number, updated_at: number, };

export type InboxList = { items: Array<InboxItem>, 
/**
 * When the current inbox token was made; `None` if there is none.
 */
token_created: number | null, 
/**
 * The folder on the server watched for card files, or `None` when the
 * account's handle is not a plain folder name.
 */
drop_folder: string | null, };

export type InboxToken = { token: string, };

export type BackendKind = "koboldcpp" | "ollama" | "llamacpp" | "openai" | "openai_chat" | "anthropic" | "gemini" | "novelai" | "horde";

export type BackendService = "mistral" | "deepseek" | "xai" | "groq" | "vllm" | "tabbyapi";

export type BackendAdmin = "off" | "locked" | "on";

export type Caps = { kind: BackendKind, model: string | null, version: string | null, context_length: number | null, max_context_length?: number, can_stream: boolean, can_abort: boolean, can_count_tokens: boolean, parallel: number, 
/**
 * Models the backend can switch between (Ollama, llama.cpp), or the files that
 * KoboldCpp can load.
 * Left out by the server when empty.
 */
models?: Array<string>, 
/**
 * Whether the model can see images. False for connections probed
 * before this was checked; refreshing the connection probes again.
 */
vision?: boolean, 
/**
 * Whether the model can call tools. True unless the backend says no.
 */
tools?: boolean, 
/**
 * The OpenAI-compatible service it is, for one with its own rules.
 */
service?: BackendService, 
/**
 * Only for KoboldCpp.
 */
admin?: BackendAdmin, 
/**
 * A llama.cpp server that loads `model`, one of `models`, when a reply
 * needs it.
 */
router?: boolean, 
/**
 * How many models the router holds at once, when it has a limit.
 */
max_loaded?: number, 
/**
 * The model could not be checked after the address or API style of its
 * server changed. Refreshing the connection checks it again.
 */
unchecked?: boolean, 
/**
 * The server does not list `model` any more. It stays until the user
 * picks another one.
 */
missing?: boolean, };

export type Connection = { id: number, 
/**
 * Connections with the same one share the address, the kind and the API
 * key.
 */
server_id: number, name: string, kind: BackendKind, base_url: string, caps: Caps, probed_at: number, rev: number, created_at: number, updated_at: number, 
/**
 * Whether an API key is stored; the key itself never comes back.
 */
has_key: boolean, 
/**
 * The same for the password of KoboldCpp's admin calls.
 */
has_admin_password: boolean, 
/**
 * The file KoboldCpp loads before a reply of this connection, one of
 * `caps.models`; null for whatever is loaded.
 */
load_model: string | null, };

export type LockSource = "request" | "chat" | "group" | "character" | "connection" | "user" | "fallback";

export type NamedRef = { id: number, name: string, };

export type ConnectionChoice = { id: number, 
/**
 * Null when the connection is gone for good.
 */
name: string | null, from: LockSource, 
/**
 * False when the connection was deleted.
 */
available: boolean, 
/**
 * The user default, when it is a different usable connection.
 */
default: NamedRef | null, 
/**
 * Whether its model can see images.
 */
vision: boolean, };

export type PresetChoice = { id: number, name: string, from: LockSource, };

export type ChatConnection = { 
/**
 * Null when there is no connection at all.
 */
connection: ConnectionChoice | null, preset: PresetChoice | null, 
/**
 * Where a lock can be set for this chat, widest first: `user`, then
 * `character:<id>` and/or `group:<id>`, then `chat:<id>`.
 */
scopes: Array<string>, };

export type ProbeConnection = { url: string, 
/**
 * For KoboldCpp, the file to load before a reply; empty for whatever is
 * loaded.
 */
model?: string, api_key?: string, 
/**
 * For KoboldCpp's admin calls.
 */
admin_password?: string, 
/**
 * Use the backend as this kind, e.g. `openai_chat` for an
 * OpenAI-compatible service through chat completions.
 */
kind?: BackendKind, 
/**
 * The OpenAI-compatible service it is, for one with its own rules.
 */
service?: BackendService, };

export type Probed = { base_url: string, caps: Caps, };

export type CreateConnection = { op_id: string, url: string, name?: string, 
/**
 * For KoboldCpp, the file to load before a reply; empty for whatever is
 * loaded.
 */
model?: string, api_key?: string, 
/**
 * For KoboldCpp's admin calls.
 */
admin_password?: string, 
/**
 * Use the backend as this kind, e.g. `openai_chat` for an
 * OpenAI-compatible service through chat completions.
 */
kind?: BackendKind, 
/**
 * The OpenAI-compatible service it is, for one with its own rules.
 */
service?: BackendService, };

export type DuplicateConnection = { op_id: string, name: string, 
/**
 * Copy the profile's own settings too.
 */
settings: boolean, };

export type SeenProfile = { id: number, base_rev: number, };

export type RemoveConnection = { op_id: string, 
/**
 * Every profile with the same `server_id`, as the user saw them.
 */
profiles: Array<SeenProfile>, };

export type UpdateConnection = { op_id: string, base_rev: number, name?: string, url?: string, 
/**
 * For KoboldCpp, the file to load before a reply; empty for whatever is
 * loaded.
 */
model?: string, 
/**
 * A new API key; an empty string removes the stored one. The key,
 * `url` and `kind` count for every connection with the same `server_id`.
 */
api_key?: string, 
/**
 * For KoboldCpp's admin calls. An empty string removes the stored one,
 * and so does a new address.
 */
admin_password?: string, 
/**
 * Use the backend as this kind, e.g. `openai_chat` for an
 * OpenAI-compatible service through chat completions.
 */
kind?: BackendKind, 
/**
 * Another OpenAI-compatible service, for every connection with the same
 * `server_id`; an empty string for none with rules of its own.
 */
service?: BackendService | '', };

export type Typing = { name: string, active: boolean, };

export type CopyPick = { characters: Array<number>, chats: Array<number>, 
/**
 * Also every chat the picked characters are in.
 */
character_chats: boolean, };

export type CopySize = { characters: number, chats: number, messages: number, images: number, lorebooks: number, personas: number, presets: number, memory_books: number, memories: number, 
/**
 * Close, not exact.
 */
bytes: number, };

export type CopyOffer = { id: string, code: string, 
/**
 * Seconds.
 */
expires_in: number, reach: Reach, size: CopySize, };

export type CheckCopy = { link: string, };

export type CopyFound = { origin: string, size: CopySize, };

export type ReceiveCopy = { op_id: string, link: string, };

export type CopyPhase = "downloading" | "reading" | "saving" | "done" | "failed" | "stopped";

export type CopyReport = { characters: number, 
/**
 * New card versions of characters already here.
 */
versions: number, chats: number, messages: number, 
/**
 * Chats already here that got new messages.
 */
extended: number, lorebooks: number, personas: number, presets: number, memory_books: number, 
/**
 * New memories, in new books and in ones already here.
 */
memories: number, tags: number, 
/**
 * Characters and chats that were already here.
 */
existing: number, 
/**
 * Records already here that differ in the copy; they stay as they are.
 */
different: number, 
/**
 * Characters and chats that are in the trash here, and stay there.
 */
in_trash: number, missing_images: number, };

export type CopyStatus = { op_id: string, phase: CopyPhase, 
/**
 * Bytes downloaded.
 */
received: number, total: number | null, report: CopyReport | null, error: ApiErrorBody | null, };

export type ApproveEndpoint = { op_id: string, url: string, all_users: boolean, };

export type RevokeEndpoint = { op_id: string, origin: string, all_users: boolean, };

export type Device = { id: number, name: string, created_at: number, last_seen_at: number, 
/**
 * The device this request came from.
 */
current: boolean, };

export type NetKind = "lan" | "vpn" | "virtual";

export type ReachAddress = { url: string, 
/**
 * Such as `Wi-Fi` or `vEthernet (WSL)`, when known.
 */
interface: string | null, kind: NetKind, };

export type Reach = { 
/**
 * The server only listens on this computer, so no phone can open it.
 */
loopback_only: boolean, 
/**
 * Network addresses such as `http://192.168.1.20:8800`, likeliest
 * first. May be empty.
 */
origins: Array<string>, 
/**
 * The same addresses with the adapter each belongs to.
 */
addresses: Array<ReachAddress>, };

export type DeviceList = { devices: Array<Device>, reach: Reach, };

export type PairingCode = { code: string, expires_at: number, 
/**
 * Seconds until it expires, by the server's clock.
 */
expires_in: number, reach: Reach, };

export type ClaimPairing = { code: string, 
/**
 * What to call the device in the list.
 */
name: string, };

export type RevokeDevice = { op_id: string, };

export type DeviceEvent = { 
/**
 * `paired` or `revoked`.
 */
op: string, id: number, name?: string, };

export type Approval = { origin: string, all_users: boolean, by_admin: boolean, created_at: number, };

export type Extension = { id: string, name: string, version: string, description: string, author: string, 
/**
 * Runs in the app page with everything the user can do.
 */
full_access: boolean, 
/**
 * For full access: an admin turned it on for this server.
 */
trusted: boolean, 
/**
 * The permissions it needs; `["full"]` for full access.
 */
needs: Array<string>, hash: string, rev: number, installed_at: number, updated_at: number, enabled: boolean, 
/**
 * What it needs that this user has not agreed to.
 */
missing: Array<string>, 
/**
 * Base revision for this user's next change.
 */
user_rev: number, 
/**
 * Whether it may run for this user, outside safe mode.
 */
allowed: boolean, 
/**
 * Whether it has a part for the browser.
 */
ui: boolean, 
/**
 * Whether it has a part that runs in the server (EXT-02).
 */
server: boolean, 
/**
 * How often its scheduled work runs.
 */
every_minutes: number | null, 
/**
 * Its server part failed several times in a row and is not called for
 * this user until they start it again.
 */
paused: boolean, 
/**
 * The last thing that went wrong in its server part for this user.
 */
problem: ExtensionProblem | null, 
/**
 * For a SillyTavern extension: its own key in SillyTavern's data. It
 * runs in an island.
 */
st_key: string | null, 
/**
 * Where it was downloaded from, for admins; `None` for one installed
 * from files.
 */
source: ExtensionSource | null, };

export type ExtensionProblem = { kind: ExtensionProblemKind, 
/**
 * `before-prompt`, `after-reply`, `import`, `schedule`, `route` or
 * `load`.
 */
event: string, 
/**
 * The extension's own words or the runtime's; may be empty.
 */
detail: string, at: number, };

export type ExtensionProblemKind = "timeout" | "memory" | "crashed" | "unusable" | "bad_answer" | "said" | "interrupted";

export type CallExtension = { op_id: string, input: unknown, 
/**
 * The chat the call is about.
 */
chat_id?: number, };

export type ExtensionSource = { 
/**
 * The address of its manifest; `None` for one from the catalog.
 */
url: string | null, checked_at: number, 
/**
 * The source does not have it any more.
 */
gone: boolean, 
/**
 * Why the last check failed.
 */
error: string | null, 
/**
 * The version waiting there.
 */
update: ExtensionUpdate | null, };

export type ExtensionUpdate = { version: string, 
/**
 * What it needs that the installed version does not.
 */
adds: Array<string>, };

export type ExtensionOffer = { id: string, name: string, version: string, description: string, author: string, full_access: boolean, needs: Array<string>, 
/**
 * How often its scheduled work runs.
 */
every_minutes: number | null, 
/**
 * Stands for all of this and its files; goes back when installing.
 */
pin: string, 
/**
 * The site its files come from, or both when there are two; empty for
 * one that comes with RustyTavern.
 */
site: string, 
/**
 * A web page about it.
 */
page: string | null, 
/**
 * What the versions after the installed one changed, newest first. Only
 * filled when looking at one that is installed.
 */
changes: Array<ExtensionChange>, };

export type ExtensionChange = { version: string, text: string, };

export type UnusableExtension = { id: string, name: string, reason: string, };

export type ExtensionCatalog = { 
/**
 * Whoever runs the server turned the catalog off.
 */
off: boolean, offers: Array<ExtensionOffer>, unusable: Array<UnusableExtension>, };

export type ExtensionFrom = { "catalog": string } | { "url": string };

export type LookAtExtension = { from: ExtensionFrom, };

export type InstallExtensionOffer = { op_id: string, from: ExtensionFrom, 
/**
 * The pin of the offer that was on screen.
 */
pin: string, 
/**
 * The installed revision this replaces; 0 for a new extension.
 */
base_rev: number, };

export type CardFields = { name: string, description?: string, personality?: string, scenario?: string, first_mes?: string, mes_example?: string, alternate_greetings?: Array<string>, creator_notes?: string, system_prompt?: string, post_history_instructions?: string, tags?: Array<string>, creator?: string, character_version?: string, };

export type CardFile = { card: CardFields, 
/**
 * Its picture as base64, in any format the library takes.
 */
image: string | null, };

export type SavedCard = { 
/**
 * The character the card with this key was saved as.
 */
character: SavedCharacter | null, };

export type SavedCharacter = { id: number, rev: number, name: string, 
/**
 * It was edited in the library after that save.
 */
changed: boolean, };

export type AddCard = { op_id: string, card: CardFields, image: string | null, key?: string, 
/**
 * Revision of the character this updates, from [`SavedCard`].
 */
base_rev?: number, };

export type StExtension = { id: string, key: string, name: string, version: string, author: string, description: string, 
/**
 * `owner/name` on GitHub.
 */
repo: string, 
/**
 * The one commit that is installed.
 */
commit: string, needs: Array<string>, script: string, style: string, 
/**
 * The global function that adds to the prompt before a reply.
 */
interceptor: string | null, 
/**
 * The folder SillyTavern keeps it in.
 */
folder: string, installed: boolean, 
/**
 * Installed, but from another commit.
 */
outdated: boolean, };

export type StExtensions = { enabled: boolean, rev: number, extensions: Array<StExtension>, };

export type StStored = { value: unknown, rev: number, };

export type StChatData = { metadata: StStored, prompts: StStored, };

export type StRole = "system" | "user" | "assistant";

export type StPlace = { "depth": number } | { "after": number };

export type StPrompt = { text: string, role: StRole, place: StPlace, };

export type StPiece = { 
/**
 * `system`, `user` or `character`.
 */
role: string, content: string, 
/**
 * The message it is, for the history.
 */
message_id: number | null, };

export type StConnection = { id: number, name: string, kind: string, };

export type StToolCallEvent = { extension: string, call: string, };

export type InstallExtension = { op_id: string, manifest: unknown, 
/**
 * The text of the file `main` names; empty when it names none.
 */
code: string, 
/**
 * The WASM component `server` names, as base64.
 */
server?: string, 
/**
 * The installed revision this replaces; 0 for a new extension.
 */
base_rev: number, };

export type EnableExtension = { op_id: string, enabled: boolean, 
/**
 * The permissions the user was shown.
 */
granted: Array<string>, base_rev: number, };

export type TrustExtension = { op_id: string, trusted: boolean, base_rev: number, };

export type ExtensionCode = { code: string, hash: string, };

export type ExtUsage = { 
/**
 * For moving the data to the trash; null when nothing was stored.
 */
id: number | null, rev: number, bytes: number, limit_bytes: number, values: number, docs: number, };

export type SetExtValue = { op_id: string, key: string, 
/**
 * `null` removes the key.
 */
value: unknown, 
/**
 * The revision the client saw; 0 for a key it believes is unset.
 */
base_rev: number, 
/**
 * Seconds until the key expires.
 */
ttl_secs?: number, };

export type ExtDocContent = { text?: string, vector?: Array<number>, meta?: unknown, };

export type ExtDocChange = { collection: string, key: string, base_rev: number, 
/**
 * The whole new document; `null` removes it.
 */
doc: ExtDocContent | null, };

export type SetExtDocs = { op_id: string, changes: Array<ExtDocChange>, };

export type ExtDoc = { key: string, text: string | null, meta: unknown, 
/**
 * Length of its vector, if it has one.
 */
dims: number | null, rev: number, updated_at: number, 
/**
 * Only when one document is read by its key.
 */
vector?: Array<number> | null, };

export type ExtDocPage = { docs: Array<ExtDoc>, 
/**
 * Pass as `after` for the next page; null on the last one.
 */
next: string | null, };

export type ExtSearch = { text?: string, vector?: Array<number>, limit?: number, };

export type ExtHit = { key: string, rev: number, meta: unknown, snippet: string, 
/**
 * Cosine similarity; null for a search by words.
 */
score: number | null, };

export type ExtStateEvent = { extension: string, key: string, 
/**
 * 0 when the key was removed.
 */
rev: number, };

export type ExtDocRef = { collection: string, key: string, 
/**
 * 0 when the document was removed.
 */
rev: number, };

export type ExtDocsEvent = { extension: string, changed: Array<ExtDocRef>, };

export type GenerateKind = "new" | "swipe" | "continue" | "impersonate" | "summary" | "text" | "unknown";

export type GenerateRequest = { op_id: string, kind: GenerateKind, 
/**
 * The message to regenerate or continue (the head by default), or for a
 * new reply the character who should speak.
 */
target?: number, connection_id?: number, 
/**
 * Send this prompt instead of building one (edited in the inspector).
 */
prompt?: string, 
/**
 * With `prompt`: the `heard` of the preview it was edited from. When a
 * message was made private since then, the reply is only for those who
 * still hear it.
 */
heard?: PromptHeard, 
/**
 * What this one reply should do. Used once: it is kept with the job,
 * never as a message or a setting.
 */
instruction?: string, 
/**
 * For a swipe: write the shown swipe again as `instruction` asks,
 * instead of a new take. Needs `base_rev`.
 */
revise?: boolean, 
/**
 * The revision of the message shown, for `revise`; an older one is a
 * conflict.
 */
base_rev?: number, 
/**
 * This tab's own overrides of reply settings (`sampler.temperature`,
 * `max_tokens`, ...). Used for this request only, never saved.
 */
overrides?: Record<string, unknown>, };

export type GenerationStatus = "queued" | "running" | "waiting" | "done" | "error" | "cancelled" | "interrupted";

export type Generation = { id: number, 
/**
 * Null for a job that belongs to no chat.
 */
chat_id: number | null, message_id: number | null, swipe_index: number | null, connection_id: number, kind: GenerateKind, status: GenerationStatus, priority: number, position: number, 
/**
 * The text so far. For an impersonation this is what goes into the
 * input box.
 */
output: string, error: string | null, prompt_tokens: number | null, rev: number, created_at: number, started_at: number | null, finished_at: number | null, 
/**
 * Summary jobs: the last message the draft covers, known once the job
 * starts. Short of the target when not every message fit the context.
 */
summary_to: number | null, 
/**
 * Summary jobs: messages up to the target that did not fit. Accept,
 * then generate again to cover them.
 */
summary_left: number | null, 
/**
 * Summary jobs: the summary revision the draft was written from.
 */
summary_rev: number | null, 
/**
 * Summary jobs: the draft left for review.
 */
draft: DraftStatus | null, 
/**
 * Set when a reply cut off by the token limit was finished to a
 * sentence end.
 */
auto_finish: AutoFinish | null, 
/**
 * What the user asked of this one reply.
 */
instruction: string | null, 
/**
 * For a revision, the swipe it started from.
 */
revised_swipe: number | null, 
/**
 * Catch-up jobs: how far the chunked run has come.
 */
catch_up: SummaryCatchUp | null, 
/**
 * Who asked for the job: `core:<feature>` or `ext:<id>`.
 */
owner: string, 
/**
 * What the queue shows for a job that is not a reply.
 */
label: string, 
/**
 * Text jobs: when the result was used, in unix seconds.
 */
used_at: number | null, 
/**
 * The character a card review is about.
 */
character_id: number | null, 
/**
 * Jobs that repair the grammar of a reply: which one.
 */
repair: Repair | null, 
/**
 * Summary, memory, tracker and grammar jobs: the token limit stopped the
 * answer, so its end is missing.
 */
cut: boolean, 
/**
 * What a job waits for while it writes nothing: its place at a service
 * that queues it (the AI Horde), or a model that is loading.
 */
progress: ServiceProgress | null, 
/**
 * A `queued` job that the server has started: it builds the prompt or
 * loads the model, and runs before every job that waits. Only
 * `GET /api/generations` and `GET /api/generations/{id}` know it; it is
 * false in events.
 */
starting: boolean, };

export type GenerationOp = "queued" | "started" | "finished" | "moved" | "requeued" | "interrupted" | "called" | "waiting" | "answered" | "progress" | "draft" | "used";

export type GenerationEvent = { op: GenerationOp, generation: Generation, };

export type GenerationText = { id: number, chat_id: number | null, message_id: number | null, swipe_index: number | null, kind: PartKind, offset: number, text: string, };

export type CancelGeneration = { op_id: string, };

export type FixGrammar = { op_id: string, 
/**
 * The replies or messages of the user, each with the revision that was
 * on screen.
 */
items: Array<DeleteItem>, 
/**
 * This tab's own overrides, as for a generation.
 */
overrides?: Record<string, unknown>, };

export type Repair = { message_id: number, changed: boolean | null, held: boolean, };

export type HeldFix = { generation_id: number, message_id: number, before: string, after: string, 
/**
 * Why it was not saved without asking.
 */
why: string, };

export type AcceptFix = { op_id: string, 
/**
 * The reply's revision that was on screen.
 */
base_rev: number, };

export type UseGeneration = { op_id: string, };

export type MoveGeneration = { op_id: string, 
/**
 * Run just before this job; leave out to move to the front.
 */
before?: number, };

export type PreviewRequest = { kind: GenerateKind, target?: number, connection_id?: number, 
/**
 * Ask the backend's tokenizer for the exact count (one extra request).
 */
exact: boolean, 
/**
 * The instruction the reply would be given, as for a generation.
 */
instruction?: string, 
/**
 * Preview a revision of the shown swipe.
 */
revise?: boolean, 
/**
 * This tab's own overrides, as for a generation.
 */
overrides?: Record<string, unknown>, };

export type Segment = { source: string, text: string, tokens: number, };

export type PromptMessage = { role: PromptRole, content: string, };

export type PromptRole = "system" | "user" | "character";

export type PromptPreview = { connection_id: number, backend: BackendKind, prompt: string, segments: Array<Segment>, 
/**
 * Estimated tokens in the prompt.
 */
tokens: number, exact_tokens: number | null, 
/**
 * History messages left out to fit the context.
 */
dropped: number, context_length: number, max_tokens: number, stop: Array<string>, 
/**
 * The prompt as messages, for chat backends. Left out otherwise.
 */
messages?: Array<PromptMessage>, 
/**
 * The JSON body the backend would receive, or did. Never holds the
 * connection's key.
 */
body: unknown, 
/**
 * Each segment against the request before this one in the chat, in
 * send order with removed segments where they were. Null when no
 * earlier request is stored.
 */
diff: Array<SegmentDiff> | null, 
/**
 * The generation whose request `diff` compares against.
 */
previous_generation_id: number | null, 
/**
 * The lore entries in this prompt and why each one fired.
 */
lore: Array<LoreUse>, 
/**
 * Regex scripts stopped by their bound, on the prompt or the reply.
 */
regex_skipped?: Array<RegexSkipped>, 
/**
 * What the speaker's group setting kept out. Absent when they know
 * the whole chat.
 */
left_out?: LeftOut, 
/**
 * Memories that applied and are not in this prompt.
 */
memories_left_out?: Array<MemoryLeftOut>, 
/**
 * Earlier messages brought back into this prompt because their words
 * came up again, in the chat's order.
 */
recalled?: Array<RecalledMessage>, 
/**
 * The tool calls the preset starts the reply with. Only in a preview:
 * a sent request has them with their results.
 */
first_calls?: Array<FirstCall>, 
/**
 * Why this prompt is not sent: it has no room for the newest message.
 * Only in a preview.
 */
does_not_fit?: string, 
/**
 * Who heard what this prompt was made from, to send back with an edited
 * one. Only in a preview of a reply.
 */
heard?: PromptHeard, };

export type PromptHeard = { 
/**
 * The characters the prompt was made for: it has the words of what each
 * of them heard. With none, of what everybody did.
 */
readers: Array<number>, 
/**
 * The newest message there was.
 */
last: number, 
/**
 * The messages that not everybody heard, also those of other chats that
 * `told` has.
 */
private: Array<HeardMessage>, 
/**
 * The messages that the memories in the prompt tell of.
 */
told?: Array<ToldMessages>, };

export type HeardMessage = { message_id: number, heard_by: Array<number>, };

export type ToldMessages = { chat_id: number, first: number, last: number, };

export type RecalledMessage = { message_id: number, 
/**
 * Its place in the chat when the prompt was built, from 1.
 */
number: number, name: string, 
/**
 * The words that matched.
 */
words: Array<string>, };

export type LeftOut = { 
/**
 * The speaker.
 */
name: string, history: MemberHistory, 
/**
 * History messages they were not in the chat for.
 */
messages: number, 
/**
 * Messages they did not hear: the prompt only says that they were
 * whispered.
 */
unheard: number, 
/**
 * The chat summary was left out: it covers something they may not
 * know.
 */
summary: boolean, };

export type FirstCall = { 
/**
 * The name of the preset's entry.
 */
label: string, tool: string, arguments: Record<string, unknown>, };

export type LoreWhy = "keyword" | "constant" | "recursion";

export type LoreUse = { 
/**
 * The book's name when the reply was made.
 */
book: string, 
/**
 * The lorebook, for books in World Info.
 */
book_id?: number, 
/**
 * The character, for a book embedded in a card.
 */
character_id?: number, 
/**
 * The memory, for an entry of a memory book.
 */
memory_id?: number, entry: string, 
/**
 * The entry's key in a lorebook, or its index in a card's book.
 */
entry_id: string, why: LoreWhy, 
/**
 * The key that matched.
 */
key?: string, 
/**
 * For recursion: the entry whose text held the key.
 */
via?: string, };

export type MessageLore = { 
/**
 * False for replies made before this was recorded.
 */
recorded: boolean, entries: Array<LoreUse>, };

export type MessageVersion = { id: number, kind: VersionKind, content: string, 
/**
 * When an edit replaced it.
 */
replaced_at: number, };

export type VersionKind = "text" | "reasoning";

export type MessageVersions = { swipe: number, versions: Array<MessageVersion>, };

export type RestoreMessageVersion = { op_id: string, base_rev: number, };

export type SegmentChange = "same" | "added" | "removed" | "changed";

export type SegmentDiff = { change: SegmentChange, source: string, 
/**
 * Index into `segments`. Null for a removed segment.
 */
index: number | null, 
/**
 * The text before, for removed and changed segments.
 */
previous?: string, previous_tokens?: number, };

export type SentSummary = { generation_id: number, message_id: number | null, swipe_index: number | null, kind: GenerateKind, status: GenerationStatus, prompt_tokens: number | null, 
/**
 * Unix seconds.
 */
sent_at: number, };

export type SentRequest = { generation_id: number, chat_id: number | null, message_id: number | null, swipe_index: number | null, kind: GenerateKind, status: GenerationStatus, 
/**
 * Unix seconds.
 */
sent_at: number, request: PromptPreview, };

export type DraftStatus = "open" | "accepted" | "discarded";

export type SummaryCatchUp = { 
/**
 * Which chunk this job is, from 1.
 */
chunk: number, 
/**
 * Messages covered by finished chunks.
 */
done: number, 
/**
 * Messages the run set out to cover.
 */
total: number, };

export type AutoFinish = { 
/**
 * The most tokens it could write.
 */
budget: number, 
/**
 * Pieces the backend streamed, about one token each.
 */
tokens: number, 
/**
 * `sentence`, `length`, `stop`, `other`, `cancelled` or `error`.
 */
finish: string, };

export type ServiceProgress = { 
/**
 * Requests ahead of this one; 0 once it is being written.
 */
queue_position: number, 
/**
 * The service's estimate of the seconds left; 0 when it has none.
 */
wait_seconds: number, 
/**
 * The file KoboldCpp loads for the reply; the job is still `queued`.
 */
loading: string | null, };

export type CharacterEntry = { id: number, name: string, creator: string | null, 
/**
 * Avatar content hash; lists use `/api/images/{image}/small`.
 */
image: string | null, animated: boolean, favorite: boolean, tags: Array<number>, chats: number, last_chat_at: number | null, created_at: number, updated_at: number, rev: number, };

export type TagKind = "normal" | "folder";

export type TagInfo = { id: number, name: string, kind: TagKind, color: string | null, color2: string | null, rev: number, 
/**
 * `pending` (shown) or `hidden` while a tag from an imported card
 * waits for review; null once approved.
 */
review: string | null, };

export type CharacterList = { total: number, characters: Array<CharacterEntry>, tags: Array<TagInfo>, };

export type SetFavorite = { op_id: string, base_rev: number, favorite: boolean, };

export type FollowPolicy = "pin" | "latest";

export type SetFollowPolicy = { op_id: string, base_rev: number, policy: FollowPolicy | null, };

export type SourceInfo = { 
/**
 * `botbooru`, `chub`, `risu` or `url`.
 */
kind: string, remote_id: string, 
/**
 * The card's page.
 */
url: string, last_checked: number | null, check_interval: number | null, watch: boolean | null, update_mode: string | null, 
/**
 * Set when the link stopped working; it is flagged, never removed.
 */
broken_since: number | null, last_error: string | null, 
/**
 * An update from the source waiting for you
 * (`GET /api/characters/{id}/remote-update`).
 */
update_id: number | null, };

export type ImportUrl = { op_id: string, url: string, 
/**
 * Import again even when a character already comes from this card.
 */
allow_duplicate?: boolean, };

export type ImportedByUrl = { id: number, existing: boolean, rev?: number, name?: string, };

export type SourceLookup = { kind: string, remote_id: string, character_id: number | null, };

export type UpdateCheck = { 
/**
 * `unchanged`, `update` or `gone`.
 */
status: string, };

export type FieldUpdate = { field: string, 
/**
 * `added`, `removed` or `changed`.
 */
change: string, current: unknown, new: unknown, };

export type FieldChange = { field: string, change: string, };

export type RemoteUpdate = { id: number, found_at: number, remote_updated: string | null, name: unknown, 
/**
 * What changed at the source, with your current value and the new one.
 */
changes: Array<FieldUpdate>, 
/**
 * What you changed since the last sync.
 */
yours: Array<FieldChange>, 
/**
 * Fields both sides changed: offer to keep yours.
 */
conflicts: Array<string>, image_changed: boolean, image_hash: string | null, };

export type RemoteUpdateView = { update: RemoteUpdate | null, };

export type AcceptUpdate = { op_id: string, base_rev: number, update_id: number, 
/**
 * Fields to keep as they are now.
 */
keep: Array<string>, keep_image: boolean, };

export type DismissUpdate = { op_id: string, update_id: number, };

export type PendingUpdate = { character_id: number, update_id: number, found_at: number, };

export type SetWatch = { op_id: string, watch: boolean, 
/**
 * Days between checks, at least 1; `None` uses
 * `library.check_interval_days` (7 unless set).
 */
check_interval_days: number | null, };

export type CharacterEvent = { "op": "created", id: number, } | { "op": "edited", id: number, } | { "op": "favorite", id: number, favorite: boolean, } | { "op": "update_available", id: number, update_id: number, };

export type TagEvent = { "op": "created", tag: TagInfo, } | { "op": "updated", tag: TagInfo, } | { "op": "assigned", tag_id: number, characters: Array<number>, } | { "op": "unassigned", tag_id: number, characters: Array<number>, };

export type VersionInfo = { id: number, name: string, image: string | null, 
/**
 * Why it was saved: import, create, edit, restore, image.
 */
reason: string, created_at: number, };

export type CharacterView = { id: number, rev: number, favorite: boolean, version_id: number, spec: string, image: string | null, animated: boolean, 
/**
 * The card's character fields (`data` for V2 and V3).
 */
fields: Record<string, unknown>, tags: Array<number>, versions: Array<VersionInfo>, follow_policy: FollowPolicy | null, 
/**
 * Where the character came from, when it was imported from a site.
 */
source: SourceInfo | null, };

export type EditCharacter = { op_id: string, base_rev: number, fields: Record<string, unknown>, };

export type NewCharacter = { op_id: string, fields: Record<string, unknown>, };

export type RestoreVersion = { op_id: string, base_rev: number, version_id: number, };

export type CharacterCreated = { id: number, rev: number, name?: string, };

export type NewTag = { op_id: string, name: string, folder: boolean, color: string | null, color2: string | null, };

export type UpdateTag = { op_id: string, base_rev: number, name?: string, folder?: boolean, color?: string | null, color2?: string | null, };

export type AssignTag = { op_id: string, tag_id: number, character_ids: Array<number>, add: boolean, };

export type StartCardReview = { op_id: string, base_rev: number, fields: Record<string, unknown>, };

export type FindingKind = "contradiction" | "missing" | "problem";

export type FindingState = "open" | "accepted" | "dismissed";

export type CardFinding = { index: number, kind: FindingKind, problem: string, 
/**
 * The field the suggestion changes.
 */
field: string | null, 
/**
 * The words to replace; empty to fill an empty field.
 */
find: string, 
/**
 * What to put there; empty removes the words, null is advice only.
 */
replace: string | null, state: FindingState, 
/**
 * Accepting it would change the card as saved now.
 */
applies: boolean, };

export type CardReview = { generation: Generation, 
/**
 * Empty until the job has ended.
 */
findings: Array<CardFinding>, 
/**
 * Expected fields that were empty in the text reviewed.
 */
missing: Array<string>, 
/**
 * The model's answer could be read. True while it is being written.
 */
readable: boolean, };

export type CardReviewState = { 
/**
 * Null when there is none, or the user is done with it.
 */
review: CardReview | null, };

export type AcceptFinding = { op_id: string, base_rev: number, generation_id: number, index: number, };

export type DismissFinding = { op_id: string, generation_id: number, index: number, };

export type McpServer = { id: number, name: string, url: string | null, 
/**
 * A program on the server's computer. Only admins have these.
 */
command: string | null, args: Array<string>, 
/**
 * Names of the saved environment variables.
 */
env: Array<string>, has_key: boolean, enabled: boolean, 
/**
 * How many tools it had when it was last checked.
 */
tools: number, checked_at: number, rev: number, };

export type CreateMcpServer = { op_id: string, name: string, url?: string, api_key?: string, command?: string, args?: Array<string>, env?: { [key in string]: string }, };

export type UpdateMcpServer = { op_id: string, base_rev: number, name?: string, enabled?: boolean, url?: string, 
/**
 * An empty string removes the saved key.
 */
api_key?: string, command?: string, args?: Array<string>, 
/**
 * Variables to set, or with `null` to remove. The others stay.
 */
env?: { [key in string]: string | null }, };

export type MemoryKind = "memory" | "topic" | "fact" | "relationship";

export type MemoryMode = "always" | "keyword";

export type MemoryPlace = "before_card" | "after_card" | "depth";

export type MemoryRole = "system" | "user" | "assistant";

export type MessageRange = { first: number, last: number, };

export type MessageRef = { chat_id: number, message_id: number, };

export type MadeFrom = { id: number, rev: number, 
/**
 * Making this memory turned that one off, so undoing it turns it on.
 */
turned_off: boolean, };

export type MemoryBook = { id: number, name: string, 
/**
 * Higher priority books, lorebooks included, keep their entries first
 * when the lore budget is short.
 */
priority: number, 
/**
 * Where it applies: `chat:<id>`, `character:<id>` or `group:<id>`.
 */
scope: string, 
/**
 * How many memories it holds.
 */
memories: number, rev: number, created_at: number, updated_at: number, };

export type Memory = { id: number, book_id: number, kind: MemoryKind, 
/**
 * Can be empty.
 */
title: string, content: string, 
/**
 * World Info keys: plain text or `/regex/`.
 */
keywords: Array<string>, mode: MemoryMode, enabled: boolean, 
/**
 * Lower goes first in the prompt; higher is kept first when the lore
 * budget is short.
 */
order: number, 
/**
 * 1 is a scene, 2 an arc made from scenes, and so on.
 */
tier: number, place: MemoryPlace, depth: number, role: MemoryRole, 
/**
 * The chat whose messages it covers; null when it covers none.
 */
chat_id: number | null, 
/**
 * The messages it covers, oldest first. Usually one range.
 */
ranges: Array<MessageRange>, 
/**
 * The memories it was made from. For a topic, all that were read for it.
 */
made_from: Array<MadeFrom>, 
/**
 * Whom a fact or relationship is about: only their replies get it. Null
 * for other kinds, and once that character is gone for good.
 */
character_id: number | null, 
/**
 * The message a fact or relationship is from, when there is one.
 */
learned_from: MessageRef | null, 
/**
 * Where a fact or relationship stopped holding: it does not count on a
 * branch with one of these messages, and goes on counting on the others.
 */
ended: Array<MessageRef>, source: SummarySource, 
/**
 * The connection and prompt that wrote it; null when a person did.
 */
connection_id: number | null, prompt: string | null, 
/**
 * A covered message was edited, deleted or shown again since the text was
 * saved, or a memory it was made from was edited.
 */
stale: boolean, rev: number, created_at: number, updated_at: number, };

export type FullMemoryBook = { book: MemoryBook, 
/**
 * In order.
 */
memories: Array<Memory>, };

export type MemoryVersion = { rev: number, title: string, content: string, keywords: Array<string>, chat_id: number | null, ranges: Array<MessageRange>, made_from: Array<MadeFrom>, source: SummarySource, connection_id: number | null, prompt: string | null, created_at: number, };

export type CreateMemoryBook = { op_id: string, name: string, 
/**
 * `chat:<id>`, `character:<id>` or `group:<id>`.
 */
scope: string, priority?: number, };

export type UpdateMemoryBook = { op_id: string, base_rev: number, name?: string, priority?: number, 
/**
 * Moves the book to another place.
 */
scope?: string, };

export type CreateMemory = { op_id: string, content: string, 
/**
 * `memory` by default, or `fact` or `relationship`, which take no
 * keywords, place or ranges.
 */
kind?: MemoryKind, 
/**
 * Whom a fact or relationship is about. Not needed in the book of a
 * character.
 */
character_id?: number, title?: string, keywords?: Array<string>, mode?: MemoryMode, enabled?: boolean, order?: number, place?: MemoryPlace, depth?: number, role?: MemoryRole, ranges?: Array<MessageRange>, };

export type UpdateMemory = { op_id: string, base_rev: number, 
/**
 * Moves it to another book. A combined memory that is on takes those it
 * was made from along; one of those cannot move alone.
 */
book_id?: number, title?: string, content?: string, keywords?: Array<string>, mode?: MemoryMode, enabled?: boolean, order?: number, place?: MemoryPlace, depth?: number, role?: MemoryRole, ranges?: Array<MessageRange>, 
/**
 * Where a fact or relationship goes on not holding. Can only leave out
 * some of its `ended`, which makes it count there again.
 */
ended?: Array<MessageRef>, };

export type RestoreMemory = { op_id: string, base_rev: number, 
/**
 * The version to bring back, by its `rev`.
 */
rev: number, };

export type MemoryLeftOutWhy = "budget" | "not_there" | "not_heard";

export type MemoryLeftOut = { memory_id: number, 
/**
 * The names when the prompt was built.
 */
book: string, memory: string, why: MemoryLeftOutWhy, };

export type MemoryDraft = { 
/**
 * Its id names the draft.
 */
generation: Generation, 
/**
 * The messages it is about; null when it combines memories or is about
 * a topic.
 */
range: MessageRange | null, 
/**
 * How many of them the model read; hidden ones are left out.
 */
messages: number, 
/**
 * The memories it combines, or that were read for its topic, in order;
 * empty for one about messages.
 */
sources: Array<MadeFrom>, 
/**
 * Set when it is about a topic.
 */
topic: TopicDraft | null, 
/**
 * Set when it looks for facts about a character. It has no text to
 * save then.
 */
facts: FactsDraft | null, 
/**
 * The book it is for; null for the chat's own, made when it is saved
 * if there is none.
 */
book_id: number | null, 
/**
 * Empty when the answer was not in the form asked for.
 */
title: string, 
/**
 * Empty until the job has ended.
 */
content: string, keywords: Array<string>, 
/**
 * The answer stopped at the token limit, so its end is missing.
 */
cut: boolean, };

export type TopicDraft = { 
/**
 * The topic when it was asked for.
 */
name: string, 
/**
 * The entry it updates; null for a new one.
 */
entry_id: number | null, 
/**
 * How many memories had no room, and are left for the next update.
 */
left: number, 
/**
 * The model found nothing about the topic in the memories it read, so
 * there is nothing to save.
 */
nothing: boolean, };

export type FactsDraft = { character_id: number, 
/**
 * Their name when it was asked.
 */
character: string, 
/**
 * Empty until the job has ended, and when it found nothing.
 */
proposals: Array<FactProposal>, 
/**
 * The model's answer could be read. True while it is being written.
 */
readable: boolean, };

export type FactAction = "add" | "change" | "remove";

export type FactState = "open" | "accepted" | "dismissed";

export type FactProposal = { 
/**
 * Its place in the answer, which names it to accept or dismiss it.
 */
index: number, action: FactAction, 
/**
 * `fact` or `relationship`.
 */
kind: MemoryKind, 
/**
 * Whom a relationship is with; empty for a fact.
 */
title: string, 
/**
 * The new text; empty to remove one.
 */
content: string, 
/**
 * The stored item it changes or removes, as the model read it.
 */
item: FactItem | null, 
/**
 * That item is another one by now, so accepting this is a conflict.
 */
changed: boolean, 
/**
 * The message it was found in, when the model named one.
 */
message_id: number | null, state: FactState, };

export type FactItem = { id: number, rev: number, content: string, };

export type FindFacts = { op_id: string, range: MessageRange, 
/**
 * Needed in a group.
 */
character_id: number | null, };

export type SettleFact = { op_id: string, 
/**
 * The proposal's `index`.
 */
index: number, };

export type SettledFact = { 
/**
 * The item added, also in place of the one it changes, which ends; null
 * when one was removed or the proposal was dismissed.
 */
memory: Memory | null, 
/**
 * How many proposals are still open. With none left the draft is done
 * with.
 */
open: number, };

export type MoveToCharacter = { op_id: string, base_rev: number, };

export type StartMemoryDraft = { op_id: string, range: MessageRange, 
/**
 * A book that applies to the chat; null for the chat's own.
 */
book_id: number | null, };

export type CombineMemories = { op_id: string, 
/**
 * A book that applies to the chat.
 */
book_id: number, memories: Array<number>, };

export type StartTopic = { op_id: string, 
/**
 * A book that applies to the chat.
 */
book_id: number, 
/**
 * Becomes the title.
 */
topic: string, keywords: Array<string>, };

export type UncombineMemory = { op_id: string, base_rev: number, };

export type SaveMemoryDraft = { op_id: string, title: string, content: string, keywords: Array<string>, mode: MemoryMode, 
/**
 * A book that applies to the chat; null for the chat's own. Not read
 * for a combined memory or a topic, which go into the book of their
 * sources.
 */
book_id: number | null, 
/**
 * The revision of the entry that a topic's update is based on.
 */
base_rev: number | null, 
/**
 * Save although the messages, the memories or the entry to update
 * changed since the model read them.
 */
changed_ok: boolean, 
/**
 * Save although other memories of the book cover some of them.
 */
overlap_ok: boolean, };

export type SavedMemoryDraft = { 
/**
 * Null when nothing was saved, for the reasons below.
 */
memory: Memory | null, 
/**
 * The messages, the memories or the entry to update changed since the
 * model read them.
 */
changed: boolean, 
/**
 * Memories of the book that cover some of the messages.
 */
overlaps: Array<Memory>, };

export type MemoryDraftOp = { op_id: string, };

export type Entry = { value: unknown, rev: number, };

export type ScopeView = { scope: string, entries: { [key in string]: Entry }, };

export type Resolved = { value: unknown, from: string, rev: number, };

export type SettingSet = { value: unknown, from: string, };

export type SettingAround = { 
/**
 * What is used when that scope sets nothing.
 */
wider: SettingSet | null, 
/**
 * What is used instead of anything that scope sets.
 */
closer: SettingSet | null, };

export type PresetInUse = { id: number, name: string, 
/**
 * Its prompt entries replace the system prompt and the prompt order.
 */
has_order: boolean, };

export type SettingsInUse = { connection: NamedRef | null, preset: PresetInUse | null, 
/**
 * The context size when no setting gives one.
 */
context_length: number | null, 
/**
 * By setting. One that nothing around the scope sets is not here.
 */
values: { [key in string]: SettingAround }, };

export type SettingChange = { scope: string, key: string, 
/**
 * `null` removes the key.
 */
value: unknown, 
/**
 * The revision the client saw; 0 for a key it believes is unset.
 */
base_rev: number, };

export type SetSettings = { op_id: string, changes: Array<SettingChange>, };

export type SetResult = { revs: Array<number>, };

export type SettingEvent = { scope: string, key: string, value: unknown, rev: number, };

export type QuickReply = { label: string, 
/**
 * What the button sends, or a slash command when it starts with `/`.
 */
text: string, 
/**
 * Hover text.
 */
title?: string, 
/**
 * Position among the buttons of its scope, lowest first.
 */
order: number, 
/**
 * False puts the text in the message box instead of sending it.
 */
send: boolean, 
/**
 * Kept, but not shown by the message box.
 */
hidden?: boolean, 
/**
 * `st` for an entry imported from a SillyTavern Quick Reply set.
 */
origin?: string, 
/**
 * The set an imported entry came from.
 */
set?: string, 
/**
 * SillyTavern fields with no equivalent here (run on startup and the
 * like). Kept for export; never acted on.
 */
st?: Record<string, unknown>, };

export type ImportQuickReplies = { op_id: string, scope: string, 
/**
 * The set as SillyTavern exported it.
 */
set: unknown, name?: string, };

export type QuickRepliesImported = { name: string, imported: number, unchanged: number, 
/**
 * Imported entries that start with a slash command.
 */
commands: number, skipped: Array<string>, };

export type RegexScript = { name: string, pattern: string, 
/**
 * `g` every match, `i` ignore case, `m` multi-line, `s` dot matches
 * newline, `u` accepted.
 */
flags: string, replacement: string, 
/**
 * Strings removed from the match before it goes into the replacement.
 */
trim?: Array<string>, on_input: boolean, on_output: boolean, prompt_only: boolean, enabled: boolean, order: number, 
/**
 * `st` from SillyTavern settings, `card` from a character card.
 */
origin?: string, 
/**
 * SillyTavern fields with no equivalent here. Kept for export.
 */
st?: Record<string, unknown>, };

export type RegexSkipped = { key: string, name: string, reason: string, };

export type RegexTest = { pattern: string, flags: string, replacement: string, trim: Array<string>, text: string, };

export type RegexTestResult = { text?: string, error?: string, };

export type ImportRegex = { op_id: string, scope: string, 
/**
 * One SillyTavern script, a list, or SillyTavern's `settings.json`.
 */
scripts: unknown, };

export type RegexImported = { imported: number, unchanged: number, skipped: Array<string>, };

export type CardRegexScript = { key: string, 
/**
 * Already allowed and among the character's scripts.
 */
added: boolean, name: string, pattern: string, 
/**
 * `g` every match, `i` ignore case, `m` multi-line, `s` dot matches
 * newline, `u` accepted.
 */
flags: string, replacement: string, 
/**
 * Strings removed from the match before it goes into the replacement.
 */
trim?: Array<string>, on_input: boolean, on_output: boolean, prompt_only: boolean, enabled: boolean, order: number, 
/**
 * `st` from SillyTavern settings, `card` from a character card.
 */
origin?: string, 
/**
 * SillyTavern fields with no equivalent here. Kept for export.
 */
st?: Record<string, unknown>, };

export type CardRegexScripts = { scripts: Array<CardRegexScript>, skipped: Array<string>, };

export type AllowCardRegex = { op_id: string, };

export type Skill = { id: number, name: string, description: string, enabled: boolean, 
/**
 * Paths of its files, the instructions first.
 */
files: Array<string>, rev: number, };

export type SkillFile = { path: string, text: string, };

export type AddSkill = { op_id: string, files: Array<SkillFile>, };

export type AddedSkill = { skill: Skill, 
/**
 * An older skill with this name went to the trash.
 */
replaced: boolean, };

export type UpdateSkill = { op_id: string, base_rev: number, enabled: boolean, };

export type SummarySource = "manual" | "generated";

export type StoredSummary = { id: number, chat_id: number, content: string, last_message_id: number, content_hash: string, source: SummarySource, connection_id: number | null, prompt: string | null, 
/**
 * A covered message was edited, deleted or shown again since this
 * revision. Saving again clears it.
 */
stale: boolean, 
/**
 * Cleared: kept and restorable, but out of the prompt.
 */
cleared: boolean, rev: number, created_at: number, updated_at: number, };

export type SummaryState = { 
/**
 * Null when the chat never had a summary (save with `base_rev` 0).
 */
summary: StoredSummary | null, 
/**
 * Summary is switched off in the prompt order, so none is sent.
 */
switched_off: boolean, 
/**
 * Automatic updates go on while it is switched off.
 */
auto_when_off: boolean, 
/**
 * The summary tells of the branch the chat is on, so saving it as it is
 * clears its out of date mark.
 */
save_confirms: boolean, };

export type SummaryVersion = { rev: number, content: string, last_message_id: number, content_hash: string, source: SummarySource, connection_id: number | null, prompt: string | null, 
/**
 * This revision cleared the summary.
 */
cleared: boolean, created_at: number, };

export type SaveSummary = { op_id: string, base_rev: number, content: string, last_message_id: number, };

export type ClearSummary = { op_id: string, base_rev: number, };

export type RestoreSummary = { op_id: string, base_rev: number, version: number, };

export type SummaryEvent = { chat_id: number, summary: StoredSummary, };

export type SummaryPosition = "before_history" | "depth";

export type GenerateSummary = { op_id: string, 
/**
 * The summary revision this tab saw, 0 when there is none; stale is a
 * 409.
 */
base_rev: number, 
/**
 * The last message to cover; by default the newest one that the
 * `summary_keep_recent` setting does not leave out.
 */
to_message_id?: number, 
/**
 * Keep going in chunks until every message up to the target is
 * covered; each chunk waits behind chat replies.
 */
catch_up?: boolean, };

export type SummaryDraft = { 
/**
 * The summary job that is running or waiting, or whose draft waits
 * for review; else the newest one if it failed (`status` `error`, no
 * draft), so the panel can show why; null when there is none.
 */
generation: Generation | null, };

export type EditSummaryDraft = { op_id: string, generation_id: number, 
/**
 * The job's revision this tab saw.
 */
base_rev: number, content: string, };

export type AcceptSummaryDraft = { op_id: string, generation_id: number, 
/**
 * The summary revision this tab saw, 0 when there is none.
 */
base_rev: number, 
/**
 * Save this text instead of the draft's.
 */
content?: string, };

export type DiscardSummaryDraft = { op_id: string, generation_id: number, };

export type Event = { seq: number, 
/**
 * `setting`, `trash`, `endpoint`, `chat`, `message`, ...
 */
kind: string, target: string, rev?: number, payload: unknown, };

export type Since = { events: Array<Event>, 
/**
 * The client's seq was pruned from the log: reload everything.
 */
resync: boolean, latest: number, more: boolean, };

export type ThemeBase = "dark" | "light";

export type Theme = { name: string, base: ThemeBase, 
/**
 * Color name (`bg`, `text`) to `#rrggbb`.
 */
colors: { [key in string]: string }, 
/**
 * The SillyTavern file it came from, as it was written.
 */
st?: unknown, };

export type ImportTheme = { op_id: string, 
/**
 * The theme file SillyTavern saved.
 */
theme: unknown, 
/**
 * Names a theme that has no name of its own, usually the file name.
 */
name?: string, };

export type ThemeImported = { 
/**
 * The settings key of the new theme.
 */
key: string, name: string, 
/**
 * Fields of the file whose color the theme uses.
 */
used: Array<string>, 
/**
 * Fields of the file the theme does not use.
 */
ignored: Array<string>, };

export type ToolPermission = "always" | "ask" | "off";

export type Tool = { name: string, 
/**
 * The name people read.
 */
label: string, 
/**
 * What the model is told it does.
 */
description: string, permission: ToolPermission, 
/**
 * The MCP server it belongs to.
 */
server: number | null, 
/**
 * Each call is a question to the user, so the tool is only on or off:
 * `always` and `ask` mean the same.
 */
question: boolean, };

export type AnswerToolCall = { op_id: string, allow: boolean, 
/**
 * The user's answer when the call has a `question`; required then,
 * with `allow` true. `allow` false skips the question.
 */
answer?: string, };

export type ToolQuestion = { text: string, 
/**
 * Answers to pick from. The user can always write their own.
 */
choices: Array<string>, };

export type ToolCallState = "asking" | "allowed" | "refused" | "running" | "done" | "failed" | "may_have_run";

export type ToolCallPart = { 
/**
 * What to answer with `POST /api/tools/calls/{step}/answer`.
 */
step: number, 
/**
 * The model's own id for the call.
 */
id: string, tool: string, label: string, 
/**
 * An object, or the text as the model wrote it when it is not JSON.
 */
arguments: unknown, state: ToolCallState, 
/**
 * Set when the call is a question. Its result is the user's answer.
 */
question?: ToolQuestion, };

export type ToolResultPart = { 
/**
 * The call it belongs to.
 */
step: number, id: string, tool: string, text: string, };

export type TrackerFieldKind = "text" | "number" | "list" | "characters";

export type TrackerField = { 
/**
 * Names the field in a state. 0 asks for a new one.
 */
id: number, name: string, kind: TrackerFieldKind, 
/**
 * The range of a number; a missing end is open.
 */
min?: number, max?: number, 
/**
 * What is kept for each character.
 */
fields?: Array<TrackerField>, };

export type TrackerTemplate = { 
/**
 * Never changes, unlike the name.
 */
key: string, name: string, fields: Array<TrackerField>, };

export type Tracker = { id: number, name: string, fields: Array<TrackerField>, rev: number, created_at: number, updated_at: number, };

export type TrackerState = { id: number, 
/**
 * The message it was written after, which can be before the last one.
 */
message_id: number, swipe_index: number, 
/**
 * By field id; an empty field has no entry. A number field has a
 * number, a list its items, and a `characters` field an object by
 * name with the values of each.
 */
values: Record<string, unknown>, 
/**
 * Somebody changed it by hand.
 */
edited: boolean, 
/**
 * Another one whenever the values change. Only good to compare: a later
 * one can be lower.
 */
rev: number, updated_at: number, };

export type ChatTracker = { tracker: Tracker, on: boolean, 
/**
 * Of the switch; 0 when it was never used in this chat.
 */
rev: number, 
/**
 * Null when the tracker is off or has no state on this branch.
 */
state: TrackerState | null, };

export type TrackerUpdate = { 
/**
 * A failed one says why in `error`.
 */
generation: Generation, 
/**
 * The message it reads up to.
 */
message_id: number, 
/**
 * The ids of the trackers it updates.
 */
trackers: Array<number>, 
/**
 * The ids of trackers that are behind too, but have read up to another
 * message. They are updated next when somebody asked, except where
 * `needs_a_person`: there it takes one more request.
 */
then: Array<number>, 
/**
 * How many older messages had no room.
 */
left: number, 
/**
 * It started by itself.
 */
auto: boolean, 
/**
 * The answer stopped at the token limit.
 */
cut: boolean, };

export type ChatTrackers = { 
/**
 * All of the user's, oldest first.
 */
trackers: Array<ChatTracker>, 
/**
 * The update that waits or runs, or the last one when it failed.
 */
update: TrackerUpdate | null, 
/**
 * Messages between automatic updates; 0 for only by hand.
 */
every: number, 
/**
 * The service wants a person to start each request, so trackers are
 * updated only by hand.
 */
needs_a_person: boolean, };

export type CreateTracker = { op_id: string, name: string, fields: Array<TrackerField>, };

export type UpdateTracker = { op_id: string, base_rev: number, name?: string, 
/**
 * All of them. A field that was there keeps its values by its id.
 */
fields?: Array<TrackerField>, };

export type TurnTracker = { op_id: string, on: boolean, base_rev: number, };

export type SeenState = { id: number, rev: number, };

export type EditTrackerState = { op_id: string, 
/**
 * Null when the tracker had no state.
 */
seen: SeenState | null, 
/**
 * The new value of each field that changes, by field id; null empties
 * one. A `characters` field takes only the characters that change, and
 * null for one removes them.
 */
values: Record<string, unknown>, };

export type RunTrackers = { op_id: string, 
/**
 * Also write a state that is up to date anew.
 */
again: boolean, };

export type TrashKind = "chat" | "group" | "character" | "tag" | "lorebook" | "lore_entry" | "persona" | "preset" | "connection" | "extension_data" | "chat_folder" | "chat_collection" | "character_collection" | "mcp_server" | "skill" | "memory_book" | "memory" | "tracker";

export type TrashItem = { kind: TrashKind, id: number, name: string, deleted_at: number, };

export type TrashTarget = { op_id: string, kind: TrashKind, id: number, base_rev?: number, };

export type TabTarget = { "kind": "chat", id: number, } | { "kind": "library" } | { "kind": "settings" } | { "kind": "trash" } | { "kind": "endpoints" } | { "kind": "connections" } | { "kind": "character", id: number, } | { "kind": "creator", name: string, } | { "kind": "tags" } | { "kind": "queue" } | { "kind": "link_library" } | { "kind": "inbox" } | { "kind": "world_info" } | { "kind": "memory" } | { "kind": "summaries" } | { "kind": "generation" } | { "kind": "tools" } | { "kind": "prompt_format" } | { "kind": "personas" } | { "kind": "regex" } | { "kind": "presets" } | { "kind": "search" } | { "kind": "cleanup" } | { "kind": "admin" } | { "kind": "devices" } | { "kind": "copy" } | { "kind": "appearance" } | { "kind": "extensions" } | { "kind": "settings_page", page: string, } | { "kind": "extension", extension: string, panel: string, };

export type Pane = "main" | "side";

export type TabSet = { tabs: Array<TabTarget>, 
/**
 * Index into `tabs` of the main pane's tab, or `None` when no tab is open.
 */
active: number | null, 
/**
 * Keys in the order they were last in front, most recent last, so
 * closing the front tab returns to the one used before it.
 */
history: Array<string>, 
/**
 * Index into `tabs` of the tab docked in the side pane.
 */
side: number | null, 
/**
 * The pane that tab actions act on.
 */
focused: Pane, };
