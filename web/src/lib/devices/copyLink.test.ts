// SPDX-License-Identifier: AGPL-3.0-or-later

import { expect, test } from 'vitest';
import type { CopySize } from '../api/types';
import { contents, copyLink, isOrigin } from './copyLink';

test('the link is the address and the code, whatever else was typed', () => {
  expect(copyLink(' http://192.168.1.20:8800/ ', 'ABCD-EFGH-JKMN')).toBe('http://192.168.1.20:8800/#/copy/ABCD-EFGH-JKMN');
  expect(copyLink('https://rt.example/#/settings', 'ABCD-EFGH-JKMN')).toBe('https://rt.example/#/copy/ABCD-EFGH-JKMN');
});

test('addresses', () => {
  expect(isOrigin('http://localhost:8800')).toBe(true);
  expect(isOrigin('192.168.1.20:8800')).toBe(false);
  expect(isOrigin('')).toBe(false);
});

test('only what is there is listed', () => {
  const size: CopySize = { characters: 1, chats: 2, messages: 0, images: 0, card_files: 0, lorebooks: 0, personas: 0, presets: 0, memory_books: 0, memories: 0, bytes: 9 };
  expect(contents(size)).toBe('1 character, 2 chats');
  expect(contents({ ...size, characters: 0, chats: 0 })).toBe('');
});

test('memory books and memories are listed', () => {
  const size: CopySize = { characters: 1, chats: 0, messages: 0, images: 0, card_files: 0, lorebooks: 0, personas: 0, presets: 0, memory_books: 1, memories: 2, bytes: 9 };
  expect(contents(size)).toBe('1 character, 1 memory book, 2 memories');
  expect(contents({ ...size, characters: 0, memory_books: 0, memories: 1 })).toBe('1 memory');
});

test('files of cards are listed after the images', () => {
  const size: CopySize = { characters: 1, chats: 0, messages: 0, images: 1, card_files: 3, lorebooks: 0, personas: 0, presets: 0, memory_books: 0, memories: 0, bytes: 9 };
  expect(contents(size)).toBe('1 character, 1 image, 3 card files');
  expect(contents({ ...size, characters: 0, images: 0, card_files: 1 })).toBe('1 card file');
});
