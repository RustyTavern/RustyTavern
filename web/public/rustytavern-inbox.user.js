// ==UserScript==
// @name         RustyTavern inbox
// @namespace    https://github.com/RustyTavern/RustyTavern
// @version      1
// @description  Send cards from Botbooru, Chub and RisuRealm to your RustyTavern inbox, and mark the ones you already have.
// @license      AGPL-3.0-or-later
// @match        https://botbooru.com/*
// @match        https://chub.ai/*
// @match        https://www.chub.ai/*
// @match        https://characterhub.org/*
// @match        https://realm.risuai.net/*
// @grant        GM_xmlhttpRequest
// @grant        GM_getValue
// @grant        GM_setValue
// @grant        GM_registerMenuCommand
// @connect      *
// @run-at       document-idle
// ==/UserScript==
// SPDX-License-Identifier: AGPL-3.0-or-later

// The server is the user's own, at any address, hence `@connect *`. Only the
// card link goes to it; the server downloads the card itself, paced and
// identified, the same way as "import by link" in the app.

(function () {
  'use strict';

  const CARD_PAGE = [
    /^https:\/\/botbooru\.com\/(character|post)\/\d+/,
    /^https:\/\/(www\.)?(chub\.ai|characterhub\.org)\/characters\/[\w.-]+\/[\w.-]+/,
    /^https:\/\/realm\.risuai\.net\/character\/[0-9a-fA-F-]{8,}/,
  ];
  const isCard = (href) => CARD_PAGE.some((re) => re.test(href));

  const settings = () => ({
    server: String(GM_getValue('server', 'http://127.0.0.1:8800')).replace(/\/+$/, ''),
    token: String(GM_getValue('token', '')),
  });

  GM_registerMenuCommand('Set RustyTavern address', () => {
    const v = prompt('RustyTavern address (for example http://127.0.0.1:8800):', settings().server);
    if (v) GM_setValue('server', v.trim());
  });
  GM_registerMenuCommand('Set inbox token', () => {
    const v = prompt('Inbox token (RustyTavern: Library, Inbox, New token):', '');
    if (v) GM_setValue('token', v.trim());
  });

  function call(method, path, body) {
    const { server, token } = settings();
    return new Promise((resolve, reject) => {
      if (!token) return reject(new Error('Set your inbox token from the userscript menu first.'));
      GM_xmlhttpRequest({
        method,
        url: server + path,
        headers: { 'content-type': 'application/json', 'x-rt-inbox-token': token },
        data: body === undefined ? undefined : JSON.stringify(body),
        timeout: 30000,
        onload: (r) => {
          let json = null;
          try { json = JSON.parse(r.responseText); } catch { /* not JSON */ }
          if (r.status >= 200 && r.status < 300) resolve(json);
          else reject(new Error((json && json.message) || `RustyTavern answered ${r.status}.`));
        },
        onerror: () => reject(new Error(`Could not reach RustyTavern at ${server}.`)),
        ontimeout: () => reject(new Error('RustyTavern did not answer in time.')),
      });
    });
  }

  // The send button for the card page being viewed.
  const button = document.createElement('button');
  button.type = 'button';
  Object.assign(button.style, {
    position: 'fixed', right: '16px', bottom: '16px', zIndex: 2147483647,
    padding: '10px 14px', borderRadius: '8px', border: '0', cursor: 'pointer',
    font: '600 14px system-ui, sans-serif', color: '#fff', background: '#8a4b2a',
    boxShadow: '0 2px 8px rgba(0,0,0,.35)',
  });
  const say = (text, busy) => { button.textContent = text; button.disabled = !!busy; };

  const STATUS = {
    queued: 'Queued in RustyTavern',
    importing: 'Importing...',
    imported: 'Imported to RustyTavern',
    existing: 'Already in RustyTavern',
  };

  async function follow(item) {
    const started = Date.now();
    while (item.status === 'queued' || item.status === 'importing') {
      say(STATUS[item.status], true);
      if (Date.now() - started > 5 * 60 * 1000) return say('Still queued; check the inbox in RustyTavern');
      await new Promise((r) => setTimeout(r, 2000));
      item = await call('GET', `/api/inbox/items/${item.id}`);
    }
    if (item.status === 'failed') say(`Failed: ${item.message || 'unknown error'}`);
    else say(STATUS[item.status] || item.status, true);
  }

  button.addEventListener('click', async () => {
    try {
      say('Sending...', true);
      await follow(await call('POST', '/api/inbox/add', { url: location.href }));
    } catch (e) {
      say(e.message);
    }
  });

  function updateButton() {
    if (isCard(location.href)) {
      if (!button.isConnected) document.body.appendChild(button);
      say('Send to RustyTavern');
      call('POST', '/api/inbox/have', { urls: [location.href] })
        .then((r) => { if (r && r.have.length) say(STATUS.existing, true); })
        .catch(() => {});
    } else {
      button.remove();
    }
  }

  // "Have it" marks on card links in lists, asked in batches.
  const asked = new WeakSet();
  async function markLinks() {
    const links = [...document.querySelectorAll('a[href]')]
      .filter((a) => !asked.has(a) && isCard(a.href));
    if (!links.length || !settings().token) return;
    links.forEach((a) => asked.add(a));
    for (let i = 0; i < links.length; i += 500) {
      const batch = links.slice(i, i + 500);
      let have;
      try {
        have = new Set((await call('POST', '/api/inbox/have', { urls: batch.map((a) => a.href) })).have.map((h) => h.url));
      } catch {
        return;
      }
      for (const a of batch) {
        if (!have.has(a.href)) continue;
        const mark = document.createElement('span');
        mark.textContent = ' \u2713 have';
        mark.title = 'Already in your RustyTavern library';
        Object.assign(mark.style, { color: '#2e7d32', fontWeight: '600', fontSize: '12px' });
        a.appendChild(mark);
      }
    }
  }

  // These sites are single-page apps: watch for navigation and new lists.
  let lastHref = '';
  let pending = 0;
  new MutationObserver(() => {
    clearTimeout(pending);
    pending = setTimeout(() => {
      if (location.href !== lastHref) { lastHref = location.href; updateButton(); }
      markLinks();
    }, 600);
  }).observe(document.documentElement, { childList: true, subtree: true });
  lastHref = location.href;
  updateButton();
  markLinks();
})();
