// SPDX-License-Identifier: MIT OR Apache-2.0

// The extension's side of the SDK: turns the calls in index.d.ts into
// messages to the app and back (docs/extension-sandbox.md, "Message
// protocol"). The web client loads this file as text, removes the one
// `export` and runs it in the sandbox's worker, so it may import nothing.

/**
 * Connects to the app, loads the extension with `load` and activates it.
 * @param {MessagePort} port
 * @param {{ id: string, version: string, sdk: string }} info
 * @param {() => Promise<{ default?: unknown }>} load
 */
export function start(port, info, load) {
  let lastId = 0;
  /** Calls waiting for an answer. */
  const pending = new Map();
  /** Functions the extension gave the app something to call: panels, actions, commands. */
  const handlers = new Map();
  /** Event name to its listeners. */
  const listeners = new Map();
  /** Revision last seen per stored record: what the next write is based on. */
  const revs = new Map();

  function call(m, p = {}) {
    return new Promise((resolve, reject) => {
      const id = ++lastId;
      pending.set(id, { resolve, reject });
      try {
        port.postMessage({ id, m, p });
      } catch {
        pending.delete(id);
        reject(failure({ code: 'bad_params', message: `${m}: only plain data can be sent, no functions or class instances` }));
      }
    });
  }

  function failure(e) {
    return Object.assign(new Error(e.message), { name: 'ExtensionError', code: e.code }, e.currentRev === undefined ? {} : { currentRev: e.currentRev });
  }

  function on(event, fn) {
    const set = listeners.get(event) ?? new Set();
    set.add(fn);
    listeners.set(event, set);
    return () => set.delete(fn);
  }

  const text = (e) => (e instanceof Error ? e.message : String(e));

  port.onmessage = async ({ data: d }) => {
    if (d.ev === 'rt-ping') return port.postMessage({ pong: d.d });
    if (d.ev === 'run') {
      // The user pressed something of ours. The app hears when it is done.
      let error = null;
      try {
        await handlers.get(d.d.target)?.(d.d);
      } catch (e) {
        error = text(e);
      }
      return call('ext.done', { run: d.d.run, error }).catch(() => undefined);
    }
    if (d.ev) {
      for (const fn of listeners.get(d.ev) ?? []) {
        try {
          await fn(d.d);
        } catch (e) {
          console.error(e);
        }
      }
      return;
    }
    const waiting = pending.get(d.id);
    pending.delete(d.id);
    if (d.ok) waiting?.resolve(d.r);
    else waiting?.reject(failure(d.e));
  };

  // ---- interface ----

  function panel({ id, title }) {
    // An event belongs to the view the user saw, which may be one or two
    // renders old by the time it gets here.
    const views = new Map();
    let n = 0;
    handlers.set(`panel:${id}`, (d) => views.get(d.view)?.get(d.node)?.(d.value));
    return {
      render(view) {
        const actions = new Map();
        const nodes = describe(view, '', actions);
        views.set(++n, actions);
        views.delete(n - 10);
        return call('ui.panel', { id, title, view: n, nodes });
      },
    };
  }

  /** The view without its functions; those go in `actions` under each node's id. */
  function describe(nodes, path, actions) {
    return nodes.map((node, i) => {
      const { key, onClick, onChange, children, items, ...rest } = node;
      const id = `${path}${key === undefined ? i : `=${key}`}`;
      const out = { ...rest };
      if (onClick || onChange) {
        out.id = id;
        actions.set(id, onClick ?? onChange);
      }
      if (children) out.children = describe(children, `${id}/`, actions);
      if (items) {
        out.items = items.map((item, j) => (item.children ? { ...item, children: describe(item.children, `${id}/${j}/`, actions) } : item));
      }
      return out;
    });
  }

  const ui = {
    toast: (message) => call('ui.toast', { text: String(message) }),
    panel,
    messageAction({ run, ...options }) {
      handlers.set(`action:${options.id}`, (d) => run({ chatId: d.chatId, messageId: d.messageId, message: d.message }));
      return call('ui.messageAction', options);
    },
    slashCommand({ run, ...options }) {
      handlers.set(`command:${options.name}`, (d) => run(d.arg, { chatId: d.chatId }));
      return call('ui.slashCommand', options);
    },
  };

  // ---- storage ----

  const seen = (key, rev) => (rev ? revs.set(key, rev) : revs.delete(key));

  async function list(prefix = '') {
    const entries = await call('storage.list', { prefix });
    for (const key of revs.keys()) if (key.startsWith(prefix) && !key.includes('/') && !(key in entries)) revs.delete(key);
    const out = {};
    for (const [key, { value, rev }] of Object.entries(entries)) {
      seen(key, rev);
      out[key] = value;
    }
    return out;
  }

  async function set(key, value, options = {}) {
    const { rev } = await call('storage.set', { key, value, rev: revs.get(key) ?? 0, ...options });
    seen(key, rev);
  }

  /** A slash cannot be part of a key, so this never equals one. */
  const docKey = (collection, key) => `${collection}/${key}`;

  function document({ rev, ...doc }, collection) {
    seen(docKey(collection, doc.key), rev);
    return doc;
  }

  async function putDoc(collection, key, doc) {
    const at = docKey(collection, key);
    const { rev } = await call('docs.put', { collection, key, doc, rev: revs.get(at) ?? 0 });
    seen(at, rev);
  }

  const docs = {
    async get(collection, key) {
      const doc = await call('docs.get', { collection, key });
      if (!doc) seen(docKey(collection, key), 0);
      return doc && document(doc, collection);
    },
    async page(collection, options = {}) {
      const page = await call('docs.page', { collection, ...options });
      return { docs: page.docs.map((d) => document(d, collection)), next: page.next };
    },
    put: putDoc,
    delete: (collection, key) => putDoc(collection, key, null),
    search: (collection, query) => call('docs.search', { collection, ...query }),
  };

  const storage = {
    get: async (key) => (await list(key))[key] ?? null,
    list,
    set,
    delete: (key) => set(key, null),
    onChange: (fn) => on('storage.change', fn),
    docs,
  };

  // ---- the chat ----

  const chat = {
    current: () => call('chat.current'),
    history: (options = {}) => call('chat.history', options),
    send: (message, options = {}) => call('chat.send', { text: message, ...options }),
    edit: (message, newText) => call('chat.edit', { id: message.id, rev: message.rev, text: newText }),
    onOpen: (fn) => on('chat.open', fn),
    onChange: (fn) => on('chat.change', fn),
  };

  // ---- its server part ----

  const server = {
    call: (name, input = null, options = {}) => call('server.call', { name, input, ...options }),
  };

  // ---- the model ----

  const ended = (job) => !['queued', 'running', 'waiting'].includes(job.status);

  const model = {
    ask: (request) => call('model.ask', request),
    async wait(id) {
      let off;
      // Listening first, so an end between the two is not missed.
      const event = new Promise((resolve) => (off = on('model.end', (job) => job.id === id && resolve(job))));
      try {
        const job = await call('model.get', { id });
        return ended(job) ? job : await event;
      } finally {
        off();
      }
    },
    list: () => call('model.list'),
    cancel: (id) => call('model.cancel', { id }),
    used: (id) => call('model.used', { id }),
  };

  const rt = { extension: { id: info.id, version: info.version }, sdk: info.sdk, ui, storage, chat, server, model };

  (async () => {
    try {
      const module = await load();
      if (typeof module.default !== 'function') throw new Error('its module has no default export that is a function');
      await module.default(rt);
      await call('ext.started');
    } catch (e) {
      await call('ext.failed', { message: text(e) }).catch(() => undefined);
    }
  })();
}
