// SPDX-License-Identifier: AGPL-3.0-or-later
// Live check, at phone width (390 px), that message text is formatted the
// same while typing, while a reply streams, and once posted (#356).
//
//   node web/scripts/format-check.cjs [server url] [screenshot folder]
//
// Needs a running server with a seeded chat (Seed NNN) and a connection to
// scripts/fake-kobold.py (docs/development.md, "Formatting check"), and
// Playwright's Chromium. It sends one message in the first chat.
const { chromium } = require('playwright');

const URL = process.argv[2] ?? 'http://127.0.0.1:8800';
const OUT = process.argv[3];
const SENT = '*She **really** smiles.* "Hello **there**," she says. "I *said* no." *She whispers "**run**" and leaves.*';
// The reply scripts/fake-kobold.py streams.
const REPLY = '*She leans in, **very** close.* "I never **said** that," *she laughs.* "Not *once*."';

/** Color, weight and slant of each visible character; markers (.mk) skipped. */
function styles(root) {
  const out = [];
  const walk = (n) => {
    if (n.nodeType === 3) {
      if (n.parentElement.closest('.mk')) return;
      const cs = getComputedStyle(n.parentElement);
      for (const ch of n.textContent) if (!/\s/.test(ch)) out.push({ ch, color: cs.color, weight: cs.fontWeight });
      return;
    }
    if (n.classList?.contains('caret')) return;
    n.childNodes.forEach(walk);
  };
  walk(root);
  return out;
}

const colors = (list) => JSON.stringify(list.map((s) => `${s.ch}:${s.color}`));

(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
  const failed = [];
  const check = (name, ok, info = '') => {
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${info ? `: ${info}` : ''}`);
    if (!ok) failed.push(name);
  };
  const shot = (loc, name) => (OUT ? loc.screenshot({ path: `${OUT}/${name}.png` }) : null);

  await page.goto(URL);
  // The chat list shows "<character>: <last message>"; seeded chats are Seed NNN.
  await page.getByText(/^Seed \d+:/).first().click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.waitFor();
  const mirror = page.locator('.live .mirror').first();

  // The message box, then send: the posted message and a streamed reply.
  await box.fill(SENT);
  await page.waitForTimeout(200);
  const typed = await mirror.evaluate(styles);
  const fit = await page.evaluate(() => {
    const ta = document.querySelector('.live textarea');
    const m = document.querySelector('.live .mirror');
    return { textarea: ta.scrollHeight, overlay: m.scrollHeight, page: document.documentElement.scrollWidth };
  });
  check('overlay is as tall as the textarea, so glyphs line up', fit.textarea === fit.overlay, JSON.stringify(fit));
  check('no sideways scroll at 390 px', fit.page <= 390, `scrollWidth ${fit.page}`);
  await shot(page.locator('.live').first(), 'message-box');
  await box.press('Enter');

  const streaming = page.locator('.md.streaming');
  await streaming.waitFor({ timeout: 15000 });
  const posted = page.locator('.md', { hasText: 'really smiles' }).last();
  const role = await posted.evaluate((el) => {
    const c = (sel) => getComputedStyle(el.querySelector(sel)).color;
    const w = (sel) => getComputedStyle(el.querySelector(sel)).fontWeight;
    return {
      action: c('p > em'),
      boldInAction: c('p > em > strong'),
      boldWeight: w('p > em > strong'),
      speech: c('p > q.dq'),
      boldInSpeech: c('p > q.dq > strong'),
      italicInSpeech: c('p > q.dq > em'),
      boldSpeechInAction: c('em > q.dq > strong'),
    };
  });
  check('action and speech have their own colors', role.action !== role.speech, JSON.stringify(role));
  check('bold in an action keeps the action color', role.boldInAction === role.action && role.boldWeight === '700');
  check('bold in speech keeps the speech color', role.boldInSpeech === role.speech);
  check('italic in speech keeps the speech color', role.italicInSpeech === role.speech);
  check('speech in an action keeps the speech color', role.boldSpeechInAction === role.speech);
  check('message box colors match the posted message', colors(typed) === colors(await posted.evaluate(styles)));
  await shot(posted, 'posted');

  await page.waitForTimeout(2000);
  await shot(streaming, 'streaming');
  await streaming.waitFor({ state: 'detached', timeout: 60000 });
  const reply = page.locator('.md', { hasText: 'leans in' }).last();
  await shot(reply, 'reply');
  await box.fill(REPLY);
  await page.waitForTimeout(200);
  check('streamed reply matches the message box for the same text', colors(await reply.evaluate(styles)) === colors(await mirror.evaluate(styles)));
  await box.fill('');

  await browser.close();
  console.log(failed.length ? `${failed.length} failed` : 'all passed');
  process.exit(failed.length ? 1 : 0);
})();
