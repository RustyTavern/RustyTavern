// SPDX-License-Identifier: AGPL-3.0-or-later

import { expect, test } from 'vitest';
import { hostsOf, permissionText, readsContent } from './permissions';

test('a part in the server reads more than the chat on screen, and says so', () => {
  expect(permissionText('chat:read', { server: false })).toBe('Read the chat you have open');
  expect(permissionText('chat:read', { server: true })).toContain('each one it runs for');
  expect(permissionText('net:api.example.com', { server: true })).toBe('Send data to api.example.com and receive data from it');
  expect(permissionText('constructor', { server: true })).toContain('constructor');
});

test('hosts change what the sandbox promises', () => {
  expect(hostsOf({ needs: ['server', 'storage'] })).toEqual([]);
  expect(hostsOf({ needs: ['server', 'net:example.com'] })).toEqual(['example.com']);
  expect(readsContent({ needs: ['storage', 'net:example.com'] })).toBe(false);
  expect(readsContent({ needs: ['characters:read'] })).toBe(true);
});
