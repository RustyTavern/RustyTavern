// SPDX-License-Identifier: AGPL-3.0-or-later
// Error messages. `server` has one entry per server error code (ErrorCode in
// crates/rt-core/src/error_code.rs), named in camelCase; params come from the
// error's `details`. A code raised in more than one situation is a group
// picked by `details.variant`, with `default` for the rest.

import type { ErrorCode } from '../../api/types';
import type { Message } from '../types';

type Camel<S extends string> = S extends `${infer H}_${infer R}` ? `${H}${Capitalize<Camel<R>>}` : S;
export type ErrorKey = Camel<ErrorCode>;
type Entry = Message | { readonly default: Message; readonly [variant: string]: Message };

const server = {
  adminOnly: {
    default: 'Only an admin can do this.',
    adminPage: 'Only an admin can open the admin page.',
    archive: 'Images are shared by everyone on this server, so only an admin can archive them.',
    extensions: 'Only an admin can install, trust or remove extensions.',
    cardFolder: 'Only an admin can choose where card files go. Leave the folder empty to use your own folder.',
    mcpProgram: 'Only an admin can use an MCP server that runs a program on this computer.',
    jsonlFolder: 'Only an admin can choose where chat files go. Leave the folder empty to use your own folder.',
    safeMode: 'Only an admin can turn safe mode off. Ask an admin, or restart the server.',
  },
  adminRequired: 'Only an administrator can change this for every account.',
  authRequired: 'Log in to continue.',
  backendError: 'The backend answered {status}: {body}',
  backendBadResponse: 'The backend sent something unexpected: {reason}',
  backendUnknown:
    'No supported backend answered at {url}. Check the address (for OpenAI-compatible services, the API root such as https://host/v1), the API key, and that the backend is running.',
  backendUnreachable: 'Could not reach the backend at {url}: {reason}',
  badImage: {
    default: 'This image could not be read ({reason}). Replace it with a PNG, JPEG, GIF or WebP.',
    attachmentType: 'Attach a PNG, JPEG, GIF or WebP image.',
    attachmentSize: 'Images can be at most {max_mb} MB and 8192 by 8192 pixels.',
  },
  badLogin: 'That name and password do not match an account.',
  cardTooLarge: 'This card file is too large to import.',
  conflict:
    '{what} was changed on another device or tab. Compare with the current version, then keep one or merge by hand.',
  copyCodeInvalid: 'This copy link does not work any more. Make a new one on the other server.',
  copyUnreachable:
    'Could not get the copy from {origin}: {reason}. Check that RustyTavern is running there and that this device can reach it, then try again.',
  csrf: 'This request is missing the x-rt-csrf header. Use the RustyTavern app or API client.',
  embedderUnavailable: {
    default: 'Search by meaning needs the built-in model, which could not be loaded: {reason}',
    findByExample: 'Could not load the embedding model, so finding by example is off: {reason}',
  },
  endpointForbidden: '{origin} points to {ip}, which RustyTavern never contacts (link-local, multicast or reserved).',
  endpointInternal: {
    default: '{origin} is on this computer or the local network. Ask an administrator to allow it.',
    download:
      '{origin} is not on the open internet, so RustyTavern will not download cards from it. Download the file and import it instead.',
  },
  endpointNotApproved: 'RustyTavern has not been allowed to connect to {origin} yet. Approve it to continue.',
  endpointUnresolved: {
    default: 'Could not find {name}: {reason}. Check the address and your network.',
    noAddress: '{name} did not resolve to any IP address. Check the address.',
  },
  extensionFailed: {
    default: '{extension} stopped working on this request. Settings, Extensions says why.',
    said: '{extension}: {reason}',
    timeout: '{extension} did not answer in time ({reason}), so it was stopped.',
    memory: '{extension} was stopped because it used more than {reason} of memory.',
    busy: '{extension} is waiting for other extensions. Try again in a moment.',
    sentTwice: '{extension} already got this request, and its answer is not known. Reload to see whether it worked.',
  },
  extensionDownload: {
    default: 'Could not get the extension from {site}: {reason}.',
    catalog: 'Could not load the extension catalog from {site}: {reason}. Try again later.',
    hash: '{name} was not installed: the file at {site} is not the one that was reviewed for the catalog. Try again later.',
  },
  extensionRefused: {
    default: '{extension} is not turned on for your account. Turn it on in Settings, Extensions.',
    notGranted: '{extension} does not have the permission {permission}, so this was refused.',
    tooManyJobs: '{extension} already has {max} model requests waiting. Try again when one is done, or stop one in the queue.',
    safeMode: 'Extensions are off in safe mode. An admin can turn safe mode off in Settings, Undo settings changes.',
    paused: '{extension} is paused because it kept failing. Start it again in Settings, Extensions.',
  },
  inboxFull: 'Your inbox already has {max} cards waiting. Try again when some are imported.',
  inboxTokenInvalid: 'This inbox token is not valid. Copy the current one from Library, Inbox.',
  inboxTokenRequired: 'This request needs your inbox token in x-rt-inbox-token. Make one under Library, Inbox.',
  internal: 'Something went wrong on the server. Check the server log for details.',
  // Shown only when the server sent no message; its message names the check that failed.
  invalid: 'The server could not use this request. Reload the page and try again.',
  mcpFailed: {
    default: 'This MCP server could not be used: {reason}.',
    key: 'This MCP server wants an API key, or does not accept this one. Check the key and try again.',
    timeout: 'This MCP server did not answer within {seconds} seconds. Check that it is running, then try again.',
  },
  moduleOff: '{name} support is turned off for your account. Turn it on in Settings, Files and SillyTavern, then try again.',
  notFound: {
    default: '{what} was not found. It may have been deleted; reload to see the latest.',
    thumbnailSize: 'Thumbnail sizes are small, list, medium and gallery.',
    requestNotStored:
      'The request for this reply is not stored. The newest {kept} requests of a chat are kept, and a reply that never started has none. Open the preview to see what the next request would send.',
  },
  opReused: 'The operation id {op} was already used for a different change. Send a new id.',
  pairCodeExpired:
    'This pairing code has expired; a code lasts 5 minutes. On a device that is signed in, open Settings, Account and devices and make a new code, then scan it again.',
  hostNotAllowed:
    'This address is not one RustyTavern answers to while it listens on this computer only. Open it at http://127.0.0.1 or http://localhost with the same port. To use another name, start RustyTavern with --host and give every account a password.',
  pairCodeInvalid:
    'This pairing code is not valid. On a device that is signed in, open Settings, Account and devices and make a new code, then scan it again.',
  pairCodeUsed:
    'This pairing code was already used; each code works once. On a device that is signed in, open Settings, Account and devices and make a new code, then scan it again.',
  proxyUntrusted:
    'This request came through a proxy, and the account has no password, so it was refused. Set a password for every account (rustytavern user passwd default), then restart RustyTavern with --trust-proxy.',
  sourceFailed: {
    default: 'Could not get the card from {site}: {reason}.',
    media: 'Could not load the image or video from {site}: {reason}.',
  },
  sourceNotACard: 'The source now sends something that is not a character card ({reason}).',
  sourceNotFound: 'Could not get the card from {site}: the site has no such card.',
  sourceRateLimited: 'Could not get the card from {site}: the site asked us to slow down. Try again in a few minutes.',
  sourceTooLarge: 'Could not get the card from {site}: {reason}.',
  storageFull:
    '{extension} has used its {max_mb} MB of storage, so this was not saved. Delete some of its data and try again.',
  unavailable: 'The server is shutting down. Try again once it is back; your change may already be saved.',
} as const satisfies Record<ErrorKey, Entry>;

export const errors = {
  server,
  /** Answers without the error shape, from a proxy or a server too old to send one. */
  http: {
    serverProblem: 'The server had a problem, so this may not have been saved. Check what is shown before trying again.',
    loadProblem: 'The server had a problem, so this could not be loaded. Try again.',
    status: 'The server answered {status}. Reload the page; if it keeps happening, check the server log.',
  },
} as const;
