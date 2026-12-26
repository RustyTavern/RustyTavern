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
  /** Functions the extension gave the app something to call: panels, messages, actions, commands. */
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

  function plain(what, data) {
    try {
      return structuredClone(data);
    } catch {
      throw failure({ code: 'bad_params', message: `${what}: only plain data can be sent, no functions or class instances` });
    }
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

  /** Turns views into data for the app and leads presses back to their functions. */
  function surface(target) {
    // An event belongs to the view the user saw, which may be one or two
    // renders old by the time it gets here.
    const views = new Map();
    let n = 0;
    handlers.set(target, (d) => views.get(d.view)?.get(d.node)?.(d.value));
    return (view) => {
      const actions = new Map();
      const nodes = describe(view, '', actions);
      views.set(++n, actions);
      views.delete(n - 10);
      return { view: n, nodes };
    };
  }

  function panel({ id, title, library }) {
    const draw = surface(`panel:${id}`);
    return { render: async (view) => call('ui.panel', { id, title, ...(library === undefined ? {} : { library }), ...draw(view) }) };
  }

  // ---- message renderers ----

  /** Renderer id to the extension's object. */
  const renderers = new Map();
  /** What is mounted: the app's slot number to its state. */
  const slots = new Map();
  /** Slot number to its newest view that was not sent yet, and who waits for it. */
  const unsent = new Map();
  let sending = false;

  // Many messages can come into view at once. Their views go out together,
  // one call at a time, so a fast scroll cannot run into the call limit.
  async function sendViews() {
    if (sending) return;
    sending = true;
    await null;
    while (unsent.size) {
      const batch = [...unsent].slice(0, 50);
      for (const [slot] of batch) unsent.delete(slot);
      try {
        const refused = await call('ui.messageViews', { views: batch.map(([slot, { view, nodes }]) => ({ slot, view, nodes })) });
        for (const [slot, { waiting }] of batch) {
          const e = refused.find((r) => r.slot === slot);
          for (const w of waiting) e ? w.reject(failure(e)) : w.resolve();
        }
      } catch (e) {
        for (const [, { waiting }] of batch) for (const w of waiting) w.reject(e);
      }
      await new Promise((r) => setTimeout(r, 30));
    }
    sending = false;
  }

  function mounted({ slot: n, renderer, chatId, message }) {
    const draw = surface(`message:${n}`);
    const state = { renderer, message, drawn: false, live: true };
    state.slot = {
      chatId,
      get message() {
        return state.message;
      },
      get mounted() {
        return state.live;
      },
      render: async (view) => {
        if (!state.live) return;
        state.drawn = true;
        // Copied here, so data that cannot be sent fails this view alone.
        const next = plain('render', draw(view));
        return new Promise((resolve, reject) => {
          // Only the newest view of a message is worth sending.
          const waiting = unsent.get(n)?.waiting ?? [];
          unsent.set(n, { ...next, waiting: [...waiting, { resolve, reject }] });
          void sendViews();
        });
      },
    };
    slots.set(n, state);
    void lifecycle(state, 'mount');
  }

  async function lifecycle(state, step) {
    const r = renderers.get(state.renderer);
    try {
      await (r?.[step] ? r[step](state.slot) : step === 'update' && r?.mount(state.slot));
    } catch (e) {
      // One message that fails must not take the others with it.
      console.error(e);
    }
    // The app still shows what it kept from the last time this message was
    // in view. A mount that draws nothing takes that away.
    if (step === 'mount' && !state.drawn) await state.slot.render([]).catch(() => undefined);
  }

  on('messages', ({ unmount, update, mount }) => {
    for (const n of unmount) {
      const state = slots.get(n);
      if (!state) continue;
      state.live = false;
      slots.delete(n);
      handlers.delete(`message:${n}`);
      for (const w of unsent.get(n)?.waiting ?? []) w.resolve();
      unsent.delete(n);
      void lifecycle(state, 'unmount');
    }
    for (const { slot, message } of update) {
      const state = slots.get(slot);
      if (!state) continue;
      state.message = message;
      void lifecycle(state, 'update');
    }
    for (const m of mount) mounted(m);
  });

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
    messageRenderer(renderer) {
      const { id } = renderer;
      renderers.set(id, renderer);
      return call('ui.messageRenderer', { id });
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

  // ---- characters ----

  const characters = {
    save: (card, options = {}) => call('characters.save', { card, ...options }),
  };

  // ---- the model ----

  const ended = (job) => !['queued', 'running', 'waiting'].includes(job.status);

  const bytes = new TextEncoder();

  const model = {
    // The same guess as `rt_prompt::estimate_tokens`, so numbers match the app's.
    estimateTokens: (said) => Math.ceil((bytes.encode(String(said)).length * 2) / 7),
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

  const rt = { extension: { id: info.id, version: info.version }, sdk: info.sdk, ui, storage, chat, server, characters, model };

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
