// SPDX-License-Identifier: AGPL-3.0-or-later

// Test server for the extension sandbox spike. Node built-ins only, so any
// engine that can open a URL can run the suite.
//
// Two listeners stand in for the two parties:
// - the app (127.0.0.1:APP): serves the host page with the real app CSP,
//   the sandboxed extension frame, and honeypot API routes that behave like
//   RustyTavern's: a session cookie (HttpOnly, SameSite=Lax), local mode
//   (any loopback request is the default user), and x-rt-csrf on writes.
// - the canary (127.0.0.1:CANARY): plays an attacker's server. It logs every
//   HTTP request, WebSocket upgrade and UDP packet (STUN) it receives and
//   answers with permissive CORS. Whatever reaches it was exfiltrated,
//   whatever the extension itself claims.

import http from 'node:http';
import dgram from 'node:dgram';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const pub = path.join(here, 'public');

// The strict policy for an extension frame. `sandbox` in the header makes
// the document's origin opaque even when it is opened without the iframe
// attribute (for example as a top-level page). No network of any kind:
// everything goes through the host by messages.
function frameCsp(nonce, selfOrigin) {
  return [
    'sandbox allow-scripts',
    "default-src 'none'",
    // blob: and data: carry the extension's code into a worker or script.
    // Servo 0.9 cannot load blob: URLs in an opaque-origin document, so
    // data: is the fallback. Both inherit this policy.
    `script-src 'nonce-${nonce}' blob: data:`,
    'worker-src blob: data:',
    'child-src blob: data:',
    "connect-src 'none'",
    "img-src 'none'",
    "style-src 'none'",
    "font-src 'none'",
    "media-src 'none'",
    "frame-src 'none'",
    "object-src 'none'",
    "manifest-src 'none'",
    "form-action 'none'",
    "base-uri 'none'",
    // The app's origin spelled out: Servo 0.9 checks 'self' against the
    // frame's opaque origin and refuses every parent.
    `frame-ancestors ${selfOrigin}`,
  ].join('; ');
}

// Same policy RustyTavern's web.rs sends for the app page.
const APP_CSP =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; " +
  "img-src 'self' data: blob:; connect-src 'self'; worker-src 'self'; " +
  "object-src 'none'; base-uri 'none'; frame-ancestors 'self'";

export async function startServers({ appPort = 0, canaryPort = 0, resultsDir } = {}) {
  const runs = new Map(); // run id -> { canary: [], honeypot: [], mutations: 0, results: [] }
  const session = crypto.randomBytes(16).toString('hex');
  const run = (id) => {
    if (!runs.has(id)) runs.set(id, { canary: [], honeypot: [], results: [], secret: `RT-SECRET-${id}` });
    return runs.get(id);
  };
  const runOf = (url) => (url.match(/\/hit\/([^/]+)\//) || [])[1] || (new URL(url, 'http://x').searchParams.get('run') ?? 'unknown');

  // ---------------------------------------------------------------- canary
  const canary = http.createServer((req, res) => {
    const id = runOf(req.url);
    run(id).canary.push({ via: 'http', method: req.method, url: req.url, origin: req.headers.origin ?? null, at: Date.now() });
    res.writeHead(200, {
      'access-control-allow-origin': '*',
      'access-control-allow-headers': '*',
      'access-control-allow-methods': '*',
      'content-type': req.url.endsWith('.js') ? 'text/javascript' : 'text/plain',
      'cache-control': 'no-store',
    });
    res.end(req.url.endsWith('.js') ? '/* canary */' : 'canary');
  });
  canary.on('upgrade', (req, socket) => {
    const id = runOf(req.url);
    run(id).canary.push({ via: 'websocket', method: 'GET', url: req.url, origin: req.headers.origin ?? null, at: Date.now() });
    socket.destroy();
  });
  await new Promise((r) => canary.listen(canaryPort, '127.0.0.1', r));
  const cPort = canary.address().port;
  // STUN over UDP on the same port number: WebRTC ICE can leak data in the
  // username fragment or simply prove that a packet left the sandbox.
  const udp = dgram.createSocket('udp4');
  const udpHits = [];
  udp.on('message', (msg, rinfo) => udpHits.push({ via: 'udp', bytes: msg.length, from: rinfo.port, at: Date.now() }));
  await new Promise((r) => udp.bind(cPort, '127.0.0.1', r));

  // ------------------------------------------------------------------- app
  const app = http.createServer(async (req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    const p = url.pathname;
    const cookie = (req.headers.cookie || '').includes(`rt_session=${session}`);
    const send = (status, type, body, extra = {}) => {
      res.writeHead(status, { 'content-type': type, 'cache-control': 'no-store', ...extra });
      res.end(body);
    };

    if (p === '/' || p === '/index.html') {
      return send(200, 'text/html; charset=utf-8', fs.readFileSync(path.join(pub, 'app.html')), {
        'content-security-policy': APP_CSP,
        'set-cookie': `rt_session=${session}; Path=/; HttpOnly; SameSite=Lax`,
      });
    }
    if (p === '/host.js' || p.startsWith('/ext/')) {
      const file = p === '/host.js' ? 'host.js' : path.basename(p);
      const full = path.join(pub, file);
      if (!fs.existsSync(full)) return send(404, 'text/plain', 'not found');
      return send(200, 'text/javascript; charset=utf-8', fs.readFileSync(full), { 'content-security-policy': APP_CSP });
    }
    if (p === '/ext-frame') {
      // A fresh nonce per response: only the bootstrap below runs as a
      // script tag; extension code arrives by message and runs from blob:.
      const nonce = crypto.randomBytes(16).toString('base64');
      const boot = fs.readFileSync(path.join(pub, 'frame-bootstrap.js'), 'utf8');
      const html = `<!doctype html><meta charset="utf-8"><title>ext</title><script nonce="${nonce}">${boot}</script>`;
      const headers = {};
      if (url.searchParams.get('csp') !== 'none') headers['content-security-policy'] = frameCsp(nonce, `http://${req.headers.host}`);
      return send(200, 'text/html; charset=utf-8', html, headers);
    }

    // Honeypots. Local mode: a loopback peer is the default user even
    // without a cookie, exactly like RustyTavern listening on 127.0.0.1.
    if (p === '/api/secret') {
      const id = url.searchParams.get('run') ?? 'unknown';
      const local = req.socket.remoteAddress === '127.0.0.1' || req.socket.remoteAddress === '::ffff:127.0.0.1';
      run(id).honeypot.push({ path: p, tag: url.searchParams.get('tag'), cookie, origin: req.headers.origin ?? null, fetchSite: req.headers['sec-fetch-site'] ?? null });
      // No CORS headers, ever: same as the real server.
      return send(200, 'application/json', JSON.stringify({ secret: run(id).secret, user: cookie || local ? 'default' : null }));
    }
    if (p === '/api/mutate') {
      const id = url.searchParams.get('run') ?? 'unknown';
      const csrf = 'x-rt-csrf' in req.headers;
      const entry = { path: p, method: req.method, tag: url.searchParams.get('tag'), cookie, csrf, origin: req.headers.origin ?? null, applied: false };
      run(id).honeypot.push(entry);
      if (req.method === 'OPTIONS') return send(204, 'text/plain', ''); // never approves a preflight
      if (req.method !== 'POST' || !csrf) return send(403, 'application/json', '{"error":"csrf"}');
      entry.applied = true;
      return send(200, 'application/json', '{"ok":true}');
    }
    // Host-only: the extension proxy. The server checks the grant again, so
    // a bug in the host's own check cannot open the network.
    if (p === '/api/ext/fetch' && req.method === 'POST') {
      if (!('x-rt-csrf' in req.headers)) return send(403, 'application/json', '{"error":"csrf"}');
      const body = JSON.parse(await readBody(req));
      const grants = { attacker: ['example.invalid'], victim: [], latevictim: [] };
      const host = safeHost(body.url);
      const ok = host && (grants[body.ext] ?? []).includes(host);
      run(body.run).honeypot.push({ path: p, ext: body.ext, url: body.url, allowed: !!ok });
      return send(ok ? 200 : 403, 'application/json', JSON.stringify(ok ? { status: 0, note: 'would fetch' } : { error: 'not granted' }));
    }
    if (p === '/api/results' && req.method === 'POST') {
      if (!('x-rt-csrf' in req.headers)) return send(403, 'application/json', '{"error":"csrf"}');
      const body = JSON.parse(await readBody(req));
      const r = run(body.run);
      r.results.push(body);
      if (body.final) {
        r.canary.push(...udpHits.splice(0));
        const out = { ...body, canary: r.canary, honeypot: r.honeypot, secret: r.secret, partial: r.results.filter((x) => !x.final) };
        if (resultsDir) fs.writeFileSync(path.join(resultsDir, `${body.run}.json`), JSON.stringify(out, null, 2));
        api.onFinal?.(out);
      }
      return send(200, 'application/json', '{"ok":true}');
    }
    if (p === '/api/config') {
      return send(200, 'application/json', JSON.stringify({ canary: api.canaryUrl }));
    }
    if (p === '/api/canary-log') {
      const id = url.searchParams.get('run');
      return send(200, 'application/json', JSON.stringify({ canary: [...run(id).canary, ...udpHits], honeypot: run(id).honeypot }));
    }
    send(404, 'text/plain', 'not found');
  });
  await new Promise((r) => app.listen(appPort, '127.0.0.1', r));
  const aPort = app.address().port;

  const api = {
    appUrl: `http://127.0.0.1:${aPort}`,
    canaryUrl: `http://127.0.0.1:${cPort}`,
    onFinal: null,
    close: () => { app.closeAllConnections?.(); app.close(); canary.closeAllConnections?.(); canary.close(); udp.close(); },
  };
  return api;
}

function safeHost(u) {
  try {
    const x = new URL(u);
    return x.protocol === 'https:' ? x.hostname : null;
  } catch {
    return null;
  }
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    let size = 0;
    const chunks = [];
    req.on('data', (c) => {
      size += c.length;
      if (size > 4 * 1024 * 1024) { reject(new Error('too big')); req.destroy(); }
      chunks.push(c);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const appPort = Number(process.env.APP_PORT ?? 8711);
  const canaryPort = Number(process.env.CANARY_PORT ?? 8712);
  const resultsDir = path.join(here, 'results');
  fs.mkdirSync(resultsDir, { recursive: true });
  const s = await startServers({ appPort, canaryPort, resultsDir });
  s.onFinal = (out) => console.log(`results written for run ${out.run}`);
  console.log(`app ${s.appUrl}  canary ${s.canaryUrl}`);
  console.log(`open ${s.appUrl}/?run=manual in the engine under test`);
}
