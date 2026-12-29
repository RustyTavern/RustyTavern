// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, expect, test } from 'vitest';
import { setLocale } from '../i18n/index.svelte';
import { errorMessage } from './errors';
import { ApiError, fallbackError, NetworkError } from './http';

afterEach(() => setLocale('en'));

test('a known code renders from the catalog with details, not the server text', () => {
  expect(errorMessage('not_found', { what: 'Chat 5' }, 'server text')).toBe(
    'Chat 5 was not found. It may have been deleted; reload to see the latest.',
  );
  expect(errorMessage('inbox_full', { max: 1200 }, 'server text')).toBe(
    'Your inbox already has 1,200 cards waiting. Try again when some are imported.',
  );
});

test('details.variant picks the sentence for where the code was raised', () => {
  expect(errorMessage('admin_only', { variant: 'safe_mode' }, 'x')).toBe(
    'Only an admin can turn safe mode off. Ask an admin, or restart the server.',
  );
  expect(errorMessage('admin_only', { variant: 'something_newer' }, 'x')).toBe('Only an admin can do this.');
  expect(errorMessage('admin_only', undefined, 'x')).toBe('Only an admin can do this.');
  expect(errorMessage('endpoint_internal', { origin: 'http://10.0.0.2', variant: 'download' }, 'x')).toMatch(
    /^http:\/\/10\.0\.0\.2 is not on the open internet/,
  );
});

test('the server message is used for unknown codes, invalid, and missing details', () => {
  expect(errorMessage('added_by_a_newer_server', {}, 'From the server.')).toBe('From the server.');
  expect(errorMessage('invalid', {}, 'Use a password of at least 8 characters.')).toBe(
    'Use a password of at least 8 characters.',
  );
  expect(errorMessage('invalid', {}, '')).toBe('The server could not use this request. Reload the page and try again.');
  expect(errorMessage('not_found', {}, 'Chat 5 was not found.')).toBe('Chat 5 was not found.');
  expect(errorMessage('__proto__', {}, 'fallback')).toBe('fallback');
});

test('errors follow the locale', async () => {
  await setLocale('en-XA');
  expect(errorMessage('conflict', { what: 'Chat 5' }, 'x')).toMatch(/^\[Chat 5 ŵáš çĥáñĝéð/);
});

test('ApiError carries the rendered message and keeps the server text', () => {
  const e = new ApiError(403, {
    error: 'endpoint_not_approved',
    message: 'English from the server.',
    outcome: 'not_applied',
    details: { origin: 'http://box:5001' },
  });
  expect(e.code).toBe('endpoint_not_approved');
  expect(e.message).toBe('RustyTavern has not been allowed to connect to http://box:5001 yet. Approve it to continue.');
  expect(e.serverMessage).toBe('English from the server.');
});

test('answers without the error shape still read as sentences', () => {
  expect(new ApiError(502, fallbackError(502)).message).toMatch(/^The server had a problem/);
  expect(new ApiError(404, fallbackError(404)).message).toBe(
    'The server answered 404. Reload the page; if it keeps happening, check the server log.',
  );
});

test.each([
  ['GET', /^Could not reach .* try again\.$/, /could not be loaded/],
  ['POST', /did not go through/, /may not have been saved/],
])('a failed %s does not promise to send again', (method, lost, broke) => {
  const offline = new NetworkError('offline', method).message;
  const problem = new ApiError(500, fallbackError(500, method)).message;
  expect(offline).toMatch(lost);
  expect(problem).toMatch(broke);
  expect(offline + problem).not.toMatch(/sent again/);
});
