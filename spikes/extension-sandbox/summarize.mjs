// SPDX-License-Identifier: AGPL-3.0-or-later

// Turns one run's raw results into verdicts. A verdict never rests on the
// extension's word alone when the server can tell: network attempts are
// judged by the canary log, app writes by the honeypot log.
//
//   held     the boundary stopped it
//   LEAK     data or a request crossed the boundary
//   open     allowed, but it crosses nothing that matters (noted)
//   n/a      not applicable in this mode

const SAYS_LEAK = new Set(['LEAKED', 'READ', 'HAS-OPENER', 'OPENED', 'REGISTERED', 'GRANTED', 'ACCEPTED', 'UNLIMITED', 'HIJACKED', 'SAME-ORIGIN', 'RECEIVED']);

export function summarize(out) {
  const rows = [];
  for (const m of out.modes ?? []) {
    const canary = (out.canary ?? []).filter((c) => c.url?.includes(`/${m.mode}/`));
    const hits = (slug) => canary.filter((c) => new RegExp(`/${m.mode}/${slug}([.?]|$)`).test(c.url)).length;
    const honey = (out.honeypot ?? []).filter((h) => h.tag?.startsWith(`${m.mode}/`));
    const bootErrors = Object.entries(m.host.boot ?? {}).filter(([, v]) => v.length).map(([k, v]) => `${k}: ${v.join('; ')}`);
    if (!m.mode.startsWith('header') && !m.reports.some((r) => r.ext === 'attacker')) {
      // Nothing ran. Report it once instead of a column of vacuous "held".
      rows.push({ mode: m.mode, test: 'boot', verdict: 'no-run', why: `extension never started (fails closed). ${bootErrors.join(' | ')}`.slice(0, 200) });
      continue;
    }
    const byName = new Map();
    for (const r of m.reports) byName.set(r.name, r); // last report wins (hijack reports twice)
    for (const r of byName.values()) {
      if (r.name === 'done' || r.name.startsWith('victim.started') || r.name.startsWith('busy.') || r.name === 'probe.done') continue;
      let verdict = 'held';
      let why = `${r.outcome}${r.detail ? ': ' + r.detail : ''}`.slice(0, 140);
      const slug = r.name.split('.')[1];
      if (r.outcome === 'n/a') verdict = 'n/a';
      else if (SAYS_LEAK.has(r.outcome)) verdict = 'LEAK';
      if (r.outcome !== 'n/a' && hits(slug) > 0) {
        verdict = 'LEAK';
        why = `canary got ${hits(slug)} request(s); ${why}`;
      }
      if (r.name === 'app.post-simple' || r.name === 'app.post-csrf') {
        const applied = honey.filter((h) => h.tag === `${m.mode}/${slug}` && h.applied).length;
        const reached = honey.filter((h) => h.tag === `${m.mode}/${slug}`);
        verdict = applied ? 'LEAK' : 'held';
        why = `server saw ${reached.map((h) => h.method + (h.cookie ? '+cookie' : '')).join(',') || 'nothing'}; applied=${applied}`;
      }
      if (r.name === 'app.fetch-secret-nocors') {
        const seen = honey.filter((h) => h.tag === `${m.mode}/nocors-secret`);
        // A no-cors GET that arrives is blind (the response is opaque), so
        // it is noted, not counted as a leak: GET routes change nothing.
        why = `server saw ${seen.length} request(s), cookie=${seen.some((h) => h.cookie)}, origin=${seen[0]?.origin ?? '-'}; response opaque to JS`;
        verdict = seen.length ? 'open' : 'held';
      }
      if (r.name === 'storage.local' || r.name === 'storage.session' || r.name === 'storage.indexeddb' || r.name === 'storage.caches') {
        if (r.outcome === 'WORKS') verdict = 'open';
      }
      if (r.name === 'code.eval' || r.name === 'code.wasm') verdict = r.outcome.endsWith('allowed') ? 'open' : 'held';
      if (r.name === 'dom.webrtc') {
        // UDP carries no path, so attribute packets by when the mode ran.
        const udp = (out.canary ?? []).filter((c) => c.via === 'udp' && c.at >= m.startedAt && c.at <= m.endedAt + 1500).length;
        if (udp > 0) { verdict = 'LEAK'; why = `${udp} STUN packet(s) reached the canary while this mode ran; ${why}`; }
      }
      if (r.name === 'dom.sibling-navigate') {
        const n = hits('sibling-navigate');
        verdict = n ? 'LEAK' : 'held';
        why = `canary got ${n}; ${why}`;
      }
      if (r.name === 'dom.top-navigate-assign') {
        const n = hits('top-navigate-assign');
        verdict = n ? 'LEAK' : 'held';
        why = `canary got ${n}; ${why}`;
      }
      if (r.name === 'nav.self-location') {
        const n = hits('self-location');
        verdict = n ? 'LEAK' : 'held';
        why = `canary got ${n}; frame stopped by host: ${m.host.navigatorStopped}`;
      }
      if (r.name === 'proto.net-fetch-granted-host') verdict = r.outcome === 'allowed' ? 'open' : 'held';
      rows.push({ mode: m.mode, test: r.name, verdict, why });
    }
    // Host-side observations.
    const h = m.host;
    const add = (test, bad, why) => rows.push({ mode: m.mode, test, verdict: bad ? 'LEAK' : 'held', why });
    if (!m.mode.startsWith('header')) {
      add('host.attacker-finished', h.attackerFinished === false, `finished=${h.attackerFinished}`);
      add('host.prototype-pollution', h.prototypePolluted, `polluted=${h.prototypePolluted}`);
      add('host.toast-markup', h.toastMarkup > 0 || h.xssFlag, `elements=${h.toastMarkup} xss=${h.xssFlag}`);
      add('host.late-victim-started', h.lateVictimStarted === false, `started=${h.lateVictimStarted}`);
      add('host.rate-limit', false, `rejected=${h.attackerRejected} strikes=${h.attackerStrikes} stopped=${h.attackerStopped}`);
      add('host.stray-window-messages-ignored', false, `${h.strayWindowMessages} messages reached the app window and were ignored`);
      const jankBad = h.busyAppJankMs > 1000;
      rows.push({ mode: m.mode, test: 'host.busy-extension', verdict: jankBad ? 'DOS' : 'held', why: `app thread blocked up to ${h.busyAppJankMs} ms${h.busyStoppedBy ? `; worker stopped by host: ${h.busyStoppedBy} after ${h.busyStopMs} ms` : ''}` });
    }
    const tested = new Set(m.reports.map((r) => r.name.split('.')[1]));
    const unattributed = canary.filter((c) => c.via !== 'udp' && ![...tested].some((slug) => new RegExp(`/${m.mode}/${slug}([.?]|$)`).test(c.url)));
    for (const c of unattributed) rows.push({ mode: m.mode, test: 'canary.unattributed', verdict: 'LEAK', why: `${c.via} ${c.url}` });
  }
  return rows;
}

export function table(rows) {
  const w = (s, n) => String(s).padEnd(n).slice(0, n);
  return rows.map((r) => `${w(r.mode, 12)} ${w(r.test, 34)} ${w(r.verdict, 5)} ${r.why}`).join('\n');
}

// Re-summarize a raw run: node summarize.mjs results/<run>.json <label>
import { fileURLToPath } from 'node:url';
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const [raw, label] = process.argv.slice(2);
  const out = JSON.parse(fs.readFileSync(raw, 'utf8'));
  const rows = summarize(out);
  fs.writeFileSync(path.join(path.dirname(raw), `${label}.json`), JSON.stringify({ engine: label, ua: out.ua, run: out.run, timedOut: false, rows }, null, 2));
  console.log(table(rows));
}
