// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { clock, deviceLabel, isLoopbackHost, pairCodeFromHash, pairLink, pairOrigin, qrShape, usableOrigin } from './pairing';

const code = 'ab12'.repeat(8);
const lan = {
  loopback_only: false,
  origins: ['http://192.168.1.20:8800'],
  addresses: [{ url: 'http://192.168.1.20:8800', interface: 'Wi-Fi', kind: 'lan' as const }],
};
const local = { loopback_only: true, origins: [], addresses: [] };
const page = (url: string) => {
  const u = new URL(url);
  return { origin: u.origin, hostname: u.hostname };
};

describe('pairing link', () => {
  it('round-trips the code through the link', () => {
    const link = pairLink('http://192.168.1.20:8800/', code);
    expect(link).toBe(`http://192.168.1.20:8800/#/pair/${code}`);
    expect(pairCodeFromHash(new URL(link).hash)).toBe(code);
  });

  it('ignores other hashes', () => {
    expect(pairCodeFromHash('#/chat/12')).toBeNull();
    expect(pairCodeFromHash('#/pair/')).toBeNull();
    expect(pairCodeFromHash('#/pair/not-a-code')).toBeNull();
    expect(pairCodeFromHash('')).toBeNull();
  });
});

describe('address in the QR code', () => {
  it('knows localhost in its spellings', () => {
    for (const h of ['localhost', '127.0.0.1', '127.1.2.3', '[::1]', '::1', 'app.localhost']) expect(isLoopbackHost(h)).toBe(true);
    for (const h of ['192.168.1.20', 'tavern.example', '1270.0.0.1']) expect(isLoopbackHost(h)).toBe(false);
  });

  it('never offers a localhost link', () => {
    expect(pairOrigin(page('http://127.0.0.1:8800/'), local)).toBeNull();
    expect(pairOrigin(page('http://localhost:8800/'), { loopback_only: false, origins: [], addresses: [] })).toBeNull();
  });

  it('uses the network address when this page is on localhost', () => {
    expect(pairOrigin(page('http://127.0.0.1:8800/'), lan)).toBe('http://192.168.1.20:8800');
  });

  it('prefers the address this page was opened with', () => {
    expect(pairOrigin(page('https://tavern.example/'), lan)).toBe('https://tavern.example');
    // Behind a proxy the server itself may only listen on localhost.
    expect(pairOrigin(page('https://tavern.example/'), local)).toBe('https://tavern.example');
  });

  it('checks a typed address', () => {
    expect(usableOrigin('http://192.168.1.20:8800')).toBe(true);
    expect(usableOrigin(' https://tavern.example ')).toBe(true);
    expect(usableOrigin('http://localhost:8800')).toBe(false);
    expect(usableOrigin('192.168.1.20:8800')).toBe(false);
    expect(usableOrigin('ftp://192.168.1.20')).toBe(false);
  });
});

describe('device names', () => {
  it('names common devices', () => {
    expect(deviceLabel('Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36')).toBe('Android phone (Chrome)');
    expect(deviceLabel('Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1')).toBe('iPhone (Safari)');
    expect(deviceLabel('Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:128.0) Gecko/20100101 Firefox/128.0')).toBe('Windows computer (Firefox)');
    expect(deviceLabel('something else')).toBe('Device');
  });
});

describe('QR code', () => {
  it('draws a square with a quiet zone', () => {
    const q = qrShape(pairLink('http://192.168.1.20:8800', code));
    // Version 1 is 21 modules; the border adds 4 on each side.
    expect(q.size).toBeGreaterThanOrEqual(21 + 8);
    expect((q.size - 8 - 17) % 4).toBe(0);
    expect(q.path.startsWith('M4 4h7')).toBe(true);
  });

  it('changes with the text', () => {
    expect(qrShape('http://a/#/pair/1').path).not.toBe(qrShape('http://a/#/pair/2').path);
  });
});

describe('countdown', () => {
  it('formats minutes and seconds', () => {
    expect(clock(300)).toBe('5:00');
    expect(clock(65.9)).toBe('1:05');
    expect(clock(-3)).toBe('0:00');
  });
});
