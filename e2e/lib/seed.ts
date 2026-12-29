// SPDX-License-Identifier: AGPL-3.0-or-later

// Synthetic data for end-to-end tests: character cards as PNG files and a
// SillyTavern user folder for `import-st`. Nothing here comes from a real
// library.

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';

export interface CardSpec {
  name: string;
  creator?: string;
  description?: string;
  firstMessage?: string;
  scenario?: string;
  /** V3 greetings that only group chats offer. */
  groupGreetings?: string[];
  tags?: string[];
  /** Changes the picture: cards with different seeds have different images. */
  imageSeed?: number;
  /** Side of the square picture in pixels. */
  size?: number;
  /**
   * One flat color stored without compression, like a careless export: big
   * on disk, and the archive's compression shrinks it a lot.
   */
  flat?: boolean;
}

function chunk(kind: string, data: Buffer): Buffer {
  const head = Buffer.alloc(4);
  head.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(kind, 'latin1'), data]);
  const tail = Buffer.alloc(4);
  tail.writeUInt32BE(crc32(body) >>> 0);
  return Buffer.concat([head, body, tail]);
}

/** A V2 character card: a PNG with the card JSON in a `chara` text chunk. */
export function cardPng(spec: CardSpec): Buffer {
  const size = spec.size ?? 8;
  const card = {
    spec: 'chara_card_v2',
    spec_version: '2.0',
    data: {
      name: spec.name,
      description: spec.description ?? `Synthetic test character ${spec.name}.`,
      first_mes: spec.firstMessage ?? `Hello, I am ${spec.name}.`,
      ...(spec.scenario ? { scenario: spec.scenario } : {}),
      tags: spec.tags ?? ['synthetic'],
      creator: spec.creator ?? 'seed',
      ...(spec.groupGreetings ? { group_only_greetings: spec.groupGreetings } : {}),
    },
  };
  // Noise, so the picture does not compress to nothing and two seeds never
  // share a content hash.
  let x = ((spec.imageSeed ?? 1) * 2654435761) >>> 0;
  const rows = Buffer.alloc(size * (1 + size * 3));
  for (let i = 0; i < rows.length; i++) {
    if (i % (1 + size * 3) === 0) {
      rows[i] = 0;
    } else if (spec.flat) {
      rows[i] = ((spec.imageSeed ?? 1) * 47 + (i % 3) * 80) & 0xff;
    } else {
      x = (Math.imul(x, 1664525) + 1013904223) >>> 0;
      rows[i] = x >>> 24;
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr.set([8, 2, 0, 0, 0], 8);
  const text = Buffer.concat([Buffer.from('chara\0', 'latin1'), Buffer.from(Buffer.from(JSON.stringify(card)).toString('base64'), 'latin1')]);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('tEXt', text),
    chunk('IDAT', deflateSync(rows, { level: spec.flat ? 0 : 6 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

function line(name: string, isUser: boolean, minute: number, mes: string, more: object = {}): string {
  return JSON.stringify({
    name,
    is_user: isUser,
    is_system: false,
    send_date: `2026-01-01T00:${String(minute % 60).padStart(2, '0')}:00.000Z`,
    mes,
    extra: {},
    ...more,
  });
}

/**
 * A Quick Reply set as SillyTavern exports it: one plain text button, one
 * built-in command, and one script that needs STscript variables and is
 * set to run by itself. An importer must keep the last one and never run it.
 */
export const QUICK_REPLY_SET = {
  version: 2,
  name: 'Scene tools',
  disableSend: false,
  placeBeforeInput: false,
  injectInput: false,
  qrList: [
    { id: 1, label: 'Wave', title: 'Say hello', message: '*waves from the doorway*' },
    { id: 2, label: 'Go on', title: '', message: '/continue' },
    {
      id: 3,
      label: 'Dice',
      title: '',
      message: '/setvar key=hp {{roll:d20}} | /echo {{getvar::hp}}',
      executeOnStartup: true,
      executeOnChatChange: true,
      executeOnUser: true,
      executeOnAi: true,
    },
  ],
};

export interface SeedOptions {
  cards?: number;
  /** How many of the first cards get a chat. */
  chats?: number;
  quickReplies?: boolean;
}

export interface Seeded {
  cards: number;
  chats: number;
  messages: number;
  quickReplyButtons: number;
}

/**
 * Writes a SillyTavern user folder (`characters/`, `chats/`,
 * `QuickReplies/`) under `dir`. Chat `i` has `1 + 4 * (i + 1)` messages,
 * every second reply with two swipes.
 */
export function seedStFolder(dir: string, options: SeedOptions = {}): Seeded {
  const cards = options.cards ?? 6;
  const chats = Math.min(options.chats ?? 3, cards);
  let messages = 0;
  mkdirSync(join(dir, 'characters'), { recursive: true });
  for (let i = 0; i < cards; i++) {
    const name = `Seed ${String(i).padStart(3, '0')}`;
    writeFileSync(
      join(dir, 'characters', `${name}.png`),
      cardPng({ name, imageSeed: i + 1, tags: ['synthetic', `group-${i % 3}`] }),
    );
    if (i >= chats) continue;
    mkdirSync(join(dir, 'chats', name), { recursive: true });
    const rows = [
      JSON.stringify({ user_name: 'You', character_name: name, chat_metadata: {} }),
      line(name, false, 0, `Hello, I am ${name}.`),
    ];
    for (let m = 1; m <= 4 * (i + 1); m++) {
      rows.push(
        m % 2
          ? line('You', true, m, `Message ${m} to ${name}.`)
          : line(name, false, m, 'two', { swipes: ['one', 'two'], swipe_id: 1, swipe_info: [{}, {}] }),
      );
    }
    messages += rows.length - 1;
    writeFileSync(join(dir, 'chats', name, 'first.jsonl'), rows.join('\n') + '\n');
  }
  let quickReplyButtons = 0;
  if (options.quickReplies ?? true) {
    mkdirSync(join(dir, 'QuickReplies'), { recursive: true });
    writeFileSync(join(dir, 'QuickReplies', 'Scene tools.json'), JSON.stringify(QUICK_REPLY_SET, null, 2));
    quickReplyButtons = QUICK_REPLY_SET.qrList.length;
  }
  return { cards, chats, messages, quickReplyButtons };
}
