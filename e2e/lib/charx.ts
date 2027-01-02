// SPDX-License-Identifier: AGPL-3.0-or-later

// A CHARX card: a zip with card.json and the card's files, stored unpacked.

import { crc32 } from 'node:zlib';

function zip(files: [string, Buffer][]): Buffer {
  const parts: Buffer[] = [];
  const index: Buffer[] = [];
  let at = 0;
  for (const [name, data] of files) {
    const path = Buffer.from(name);
    // Shared by both headers: version, flags, method, time, date, sums, sizes.
    const about = Buffer.alloc(26);
    about.writeUInt16LE(20, 0);
    about.writeUInt16LE(0x21, 8);
    about.writeUInt32LE(crc32(data), 10);
    about.writeUInt32LE(data.length, 14);
    about.writeUInt32LE(data.length, 18);
    about.writeUInt16LE(path.length, 22);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(at, 10);
    const local = Buffer.concat([Buffer.from('PK\x03\x04'), about, path, data]);
    parts.push(local);
    index.push(Buffer.concat([Buffer.from('PK\x01\x02\x14\x00', 'latin1'), about, tail, path]));
    at += local.length;
  }
  const names = Buffer.concat(index);
  const end = Buffer.alloc(22);
  end.write('PK\x05\x06', 'latin1');
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(names.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, names, end]);
}

/** A V3 card whose main icon is `files[icon]`. */
export function charx(name: string, icon: string, files: Record<string, Buffer>): Buffer {
  const card = {
    spec: 'chara_card_v3',
    spec_version: '3.0',
    data: { name, first_mes: 'Hello.', assets: [{ type: 'icon', name: 'main', ext: 'png', uri: `embeded://${icon}` }] },
  };
  return zip([['card.json', Buffer.from(JSON.stringify(card))], ...Object.entries(files)]);
}
