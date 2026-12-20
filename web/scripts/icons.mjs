// SPDX-License-Identifier: AGPL-3.0-or-later
// Draws the PNG app icons (same picture as public/icon.svg) without any
// image library: a few filled shapes, encoded as PNG with node's zlib.
// Run: node scripts/icons.mjs
import { writeFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';

function crc32(buf) {
  let c, crc = 0xffffffff;
  for (const b of buf) {
    c = (crc ^ b) & 0xff;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    crc = (crc >>> 8) ^ c;
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(td));
  return Buffer.concat([len, td, crc]);
}

const hex = (h) => [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)];

function inRound(x, y, rx, ry, rw, rh, r) {
  if (x < rx || y < ry || x > rx + rw || y > ry + rh) return false;
  const cx = Math.min(Math.max(x, rx + r), rx + rw - r);
  const cy = Math.min(Math.max(y, ry + r), ry + rh - r);
  return (x - cx) ** 2 + (y - cy) ** 2 <= r * r;
}

// Shapes in the 64-unit space of icon.svg, painted in order.
const shapes = [
  [0, 0, 64, 64, 14, '#15171d'],
  [42, 26, 11, 18, 6, '#b7642c'],
  [42, 31, 6, 8, 2, '#15171d'],
  [14, 18, 28, 32, 5, '#b7642c'],
  [14, 18, 28, 8, 4, '#f2e6cf'],
  [20, 30, 3, 15, 1.5, '#8a4a1f'],
  [27, 30, 3, 15, 1.5, '#8a4a1f'],
  [34, 30, 3, 15, 1.5, '#8a4a1f'],
];

function draw(size) {
  const s = size / 64;
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0;
    for (let x = 0; x < size; x++) {
      let px = [0, 0, 0, 0];
      for (const [rx, ry, rw, rh, r, col] of shapes) {
        if (inRound((x + 0.5) / s, (y + 0.5) / s, rx, ry, rw, rh, r)) px = [...hex(col), 255];
      }
      raw.set(px, y * (size * 4 + 1) + 1 + x * 4);
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

for (const size of [192, 512]) writeFileSync(new URL(`../public/icon-${size}.png`, import.meta.url), draw(size));
