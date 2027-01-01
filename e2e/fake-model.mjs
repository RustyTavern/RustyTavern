#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later

// A stand-in model server for end-to-end tests and for trying the UI by
// hand with no real backend. It speaks the parts of two protocols that
// RustyTavern uses:
//
//   --kind kobold   KoboldCpp: probe endpoints, token count, abort and
//                   /api/extra/generate/stream (SSE)
//   --kind openai   OpenAI-compatible: /v1/models, /v1/completions and
//                   /v1/chat/completions (SSE)
//   --kind horde    AI Horde: models, workers, submit, status and cancel;
//                   the reply is done after three status requests
//   --kind llamacpp llama.cpp's server without a model (a router): /props,
//                   /models, /tokenize and /completion (SSE) for two models;
//                   with the `single` option, a server started with one model
//   --kind novelai  NovelAI: /oa/v1/models and /oa/v1/chat/completions
//
// Run it by hand:
//
//   node e2e/fake-model.mjs --port 5001 --reply "Hello from the fake model."
//
// Add --vision to make it a model that sees images, or --admin for a
// KoboldCpp that can switch between two models (3 seconds each time).
//
// GET /__requests returns every generate request it received, so a test
// can check what the server sent.
//
// The KoboldCpp side honours `max_length` (one word is one token) and ends
// with a `finish_reason` like the real one. A prompt that already ends with
// the start of the reply gets the rest of it, the way a model continues a
// partial reply.

import http from 'node:http';
import { pathToFileURL } from 'node:url';

const DEFAULT_REPLY = 'The lantern flickers twice. Then the door opens.';

/**
 * @typedef {object} FakeModelOptions
 * @property {'kobold' | 'openai' | 'horde' | 'llamacpp' | 'novelai'} [kind]
 * @property {number} [port] 0 picks a free port.
 * @property {string} [reply] Text streamed back, one word at a time.
 * @property {number} [delayMs] Wait before each token.
 * @property {number} [polls] AI Horde: status requests until the reply is done.
 * @property {string} [thinking] OpenAI: thinking streamed before the reply,
 *   as `reasoning_content`.
 * @property {boolean} [vision] Says the model can see images (a KoboldCpp
 *   vision projector, or `image` in the OpenAI model's input modalities).
 * @property {string[]} [models] OpenAI: the models it lists.
 * @property {string} [owner] OpenAI: what the list says owns the models, which
 *   is how vLLM, TabbyAPI and KoboldCpp name themselves.
 * @property {FakeAdmin} [admin] KoboldCpp: started with `--admin --admindir`.
 * @property {FakeRouter} [router] llama.cpp: the models it can load.
 * @property {{ id: string, context: number, slots: number }} [single]
 *   llama.cpp: started with this model instead. `context` is what one slot has.
 *
 * @typedef {object} FakeAdmin
 * @property {{ file: string, model: string, context: number }[]} files The
 *   admin folder. The first one is the model it was started with.
 * @property {string} [password]
 * @property {number} [loadMs] How long a load takes. Nothing answers then.
 * @property {boolean} [noStart] `initial_model` is not in its list.
 *
 * @typedef {object} FakeRouter
 * @property {{ id: string, context: number, broken?: boolean }[]} models None
 *   is loaded at first. A broken one fails to load.
 * @property {number} [loadMs] How long a load takes.
 * @property {number} [most] How many models it says it holds at once; 4 when left out.
 *
 * @typedef {object} FakeModel
 * @property {string} url
 * @property {number} port
 * @property {any[]} requests Bodies of the generate requests received.
 * @property {string[]} aborted KoboldCpp genkeys that were aborted, or AI
 *   Horde requests that were cancelled.
 * @property {(reply: string) => void} setReply
 * @property {(replies: string[]) => void} setReplies One reply for each of the
 *   next requests; after those `reply` is used again. A text model calls a
 *   tool with `<tool_call>{"name": ..., "arguments": {...}}</tool_call>`.
 * @property {(ms: number) => void} setDelay
 * @property {(polls: number) => void} setPolls
 * @property {(models: string[]) => void} setModels
 * @property {(owner: string) => void} setOwner
 * @property {string[]} loads KoboldCpp files or llama.cpp models that were loaded.
 * @property {(files: FakeAdmin['files'], now?: string) => void} restart KoboldCpp
 *   is started by hand with the first of these, which are in its admin folder
 *   now. Then somebody loads `now` on its own page.
 * @property {(n: number) => void} failLoad The nth load from now fails, and
 *   the start model comes back.
 * @property {() => Promise<void>} close
 */

/** Splits text into tokens that join back to the same text. */
function tokens(text) {
  return text.match(/\s*\S+/g) ?? [];
}

function readJson(req) {
  return new Promise((resolve) => {
    let raw = '';
    req.setEncoding('utf8');
    req.on('data', (c) => (raw += c));
    req.on('end', () => {
      try {
        resolve(raw ? JSON.parse(raw) : {});
      } catch {
        resolve({});
      }
    });
  });
}

function json(res, body, status = 200) {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * @param {FakeModelOptions} [options]
 * @returns {Promise<FakeModel>}
 */
export async function startFakeModel(options = {}) {
  const kind = options.kind ?? 'kobold';
  let reply = options.reply ?? DEFAULT_REPLY;
  /** @type {string[]} */
  let next = [];
  const nextReply = () => next.shift() ?? reply;
  let delayMs = options.delayMs ?? 5;
  let polls = options.polls ?? 3;
  let models = options.models ?? ['fake-chat'];
  let owner = options.owner;
  const thinking = tokens(options.thinking ?? '').map((t) => ({ reasoning_content: t }));
  const requests = [];
  const aborted = [];
  const vision = options.vision ?? false;
  const admin = options.admin;
  let loaded = admin?.files[0] ?? { file: '', model: 'Fake-7B', context: 8192 };
  let loadedAt = 0;
  /** @type {string[]} */
  const loads = [];
  let startedAt = Date.now();
  let failAt = 0;
  const mayAdmin = (req) => !admin?.password || req.headers.authorization === `Bearer ${admin.password}`;

  /** Streams the reply as server-sent events; `frame` shapes one token.
   *  `done` may be a function of the tokens sent, for a closing event. */
  async function stream(req, res, frame, done, stopped = () => false, list = tokens(nextReply())) {
    res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' });
    let gone = false;
    req.on('close', () => (gone = true));
    for (const t of list) {
      await sleep(delayMs);
      if (gone || stopped()) break;
      res.write(frame(t));
    }
    if (done && !gone) res.write(typeof done === 'function' ? done() : done);
    res.end();
  }

  /** The KoboldCpp reply to a prompt: the rest of the reply when the prompt
   *  already ends with its start, cut to `limit` tokens. */
  function koboldReply(prompt, limit) {
    const all = tokens(nextReply());
    let from = 0;
    for (let k = all.length - 1; k > 0; k--) {
      if (prompt.endsWith(all.slice(0, k).join(''))) {
        from = k;
        break;
      }
    }
    const rest = all.slice(from);
    const cut = Number.isFinite(limit) && rest.length >= limit;
    return { list: cut ? rest.slice(0, limit) : rest, cut };
  }

  const kobold = {
    'GET /api/extra/version': (_req, res) => json(res, { result: 'KoboldCpp', version: '1.99.0', parallelrequests: 1, vision, admin: !admin ? 0 : admin.password ? 2 : 1 }),
    'GET /api/v1/model': (_req, res) => json(res, { result: `koboldcpp/${loaded.model}` }),
    'GET /api/extra/true_max_context_length': (_req, res) => json(res, { value: loaded.context }),
    'GET /api/admin/list_options': (req, res) => json(res, admin && mayAdmin(req) ? [...admin.files.map((f) => f.file), ...(admin.noStart ? [] : ['initial_model']), 'unload_model'] : []),
    'GET /api/extra/perf': (_req, res) => json(res, { uptime: (Date.now() - startedAt) / 1000 }),
    'POST /api/admin/reload_config': async (req, res) => {
      const { filename } = await readJson(req);
      const next = filename === 'initial_model' && !admin?.noStart ? admin?.files[0] : admin?.files.find((f) => f.file === filename);
      if (!next || !mayAdmin(req)) return json(res, { success: false });
      loads.push(filename);
      json(res, { success: true });
      loaded = loads.length === failAt ? admin.files[0] : next;
      startedAt = Date.now();
      loadedAt = Date.now() + (admin?.loadMs ?? 300);
    },
    'POST /api/extra/tokencount': async (req, res) => {
      const b = await readJson(req);
      json(res, { value: String(b.prompt ?? '').split(/\s+/).filter(Boolean).length });
    },
    'POST /api/extra/abort': async (req, res) => {
      const b = await readJson(req);
      aborted.push(String(b.genkey ?? ''));
      json(res, { success: 'true' });
    },
    'POST /api/extra/generate/stream': async (req, res) => {
      const b = await readJson(req);
      requests.push(b);
      const key = String(b.genkey ?? '');
      const { list, cut } = koboldReply(String(b.prompt ?? ''), Number(b.max_length ?? Infinity));
      await stream(
        req,
        res,
        (t) => `event: message\ndata: ${JSON.stringify({ token: t, finish_reason: null })}\n\n`,
        () => `event: message\ndata: ${JSON.stringify({ token: '', finish_reason: cut ? 'length' : 'stop' })}\n\n`,
        () => aborted.includes(key),
        list,
      );
    },
  };

  const openai = {
    'GET /v1/models': (_req, res) => json(res, {
        object: 'list',
        data: models.map((id) => ({
          id,
          object: 'model',
          ...(owner ? { owned_by: owner } : {}),
          context_length: 8192,
          architecture: { input_modalities: vision ? ['text', 'image'] : ['text'] },
        })),
      }),
    'POST /v1/completions': async (req, res) => {
      const b = await readJson(req);
      requests.push(b);
      await stream(req, res, (t) => `data: ${JSON.stringify({ choices: [{ index: 0, text: t }] })}\n\n`, 'data: [DONE]\n\n');
    },
    'POST /v1/chat/completions': async (req, res) => {
      const b = await readJson(req);
      requests.push(b);
      await stream(
        req,
        res,
        (t) => `data: ${JSON.stringify({ choices: [{ index: 0, delta: t }] })}\n\n`,
        'data: [DONE]\n\n',
        undefined,
        [...thinking, ...tokens(nextReply()).map((t) => ({ content: t }))],
      );
    },
  };

  /** Status requests seen for each AI Horde request, by its id. */
  const asked = new Map();
  const horde = {
    'GET /api/v2/status/models': (_req, res) => json(res, [{ name: 'koboldcpp/Fake-7B', count: 2, type: 'text' }]),
    'GET /api/v2/workers': (_req, res) => json(res, [{ models: ['koboldcpp/Fake-7B'], max_context_length: 8192, maintenance_mode: false }]),
    'GET /api/v2/find_user': (_req, res) => json(res, { message: 'User not found', rc: 'UserNotFound' }, 404),
    'POST /api/v2/generate/text/async': async (req, res) => {
      requests.push(await readJson(req));
      const id = `job-${requests.length}`;
      asked.set(id, 0);
      json(res, { id, kudos: 1 }, 202);
    },
  };
  /** `/api/v2/generate/text/status/{id}`: look or cancel. */
  function hordeStatus(req, res, id) {
    if (!asked.has(id) || aborted.includes(id)) return json(res, { message: 'Request not found', rc: 'RequestNotFound' }, 404);
    if (req.method === 'DELETE') {
      aborted.push(id);
      return json(res, { done: false, generations: [] });
    }
    asked.set(id, asked.get(id) + 1);
    const left = Math.max(0, polls - asked.get(id));
    const generations = left ? [] : [{ text: reply, state: 'ok', model: 'koboldcpp/Fake-7B', gen_metadata: [] }];
    return json(res, { done: !left, faulted: false, is_possible: true, queue_position: left, wait_time: left * 2, generations });
  }

  const novelai = {
    'GET /oa/v1/models': (_req, res) => json(res, { object: 'list', data: [{ id: 'glm-4-6', object: 'model', owned_by: 'novelai' }] }),
    'POST /oa/v1/chat/completions': openai['POST /v1/chat/completions'],
  };

  const router = options.router ?? { models: [{ id: 'small', context: 4096 }, { id: 'big', context: 16384 }] };
  /** The status of each llama.cpp model that is not unloaded. */
  const states = new Map();
  const failed = new Set();
  const refuse = (res, code, message) => json(res, { error: { code, message, type: code === 400 ? 'invalid_request_error' : 'server_error' } }, code);
  /** The model a request names, loaded first like the real router does. Null when it was refused. */
  async function routed(req, res, id) {
    if (options.single) return options.single;
    if (!id) return refuse(res, 400, 'model name is missing from the request'), null;
    const model = router.models.find((m) => m.id === id);
    if (!model) return refuse(res, 400, `model '${id}' not found`), null;
    if (states.get(id) !== 'loaded') {
      if (new URL(req.url, 'http://x').searchParams.get('autoload') === 'false') return refuse(res, 400, 'model is not loaded'), null;
      if (!states.has(id)) {
        loads.push(id);
        failed.delete(id);
        states.set(id, 'loading');
        setTimeout(() => {
          if (model.broken) failed.add(id);
          if (model.broken) states.delete(id);
          else states.set(id, 'loaded');
        }, router.loadMs ?? 300);
      }
      while (states.get(id) === 'loading') await sleep(10);
      if (!states.has(id)) return refuse(res, 500, `model name=${id} failed to load`), null;
    }
    return model;
  }

  const llamacpp = {
    'GET /props': async (req, res) => {
      const id = new URL(req.url, 'http://x').searchParams.get('model');
      if (!id && !options.single) {
        return json(res, {
          role: 'router', max_instances: router.most ?? 4, models_autoload: true, model_alias: 'llama-server', model_path: 'none',
          default_generation_settings: { params: null, n_ctx: 0 }, build_info: 'b9999-fake',
        });
      }
      const model = await routed(req, res, id);
      if (model) json(res, { default_generation_settings: { params: {}, n_ctx: model.context }, total_slots: model.slots ?? 1, model_alias: model.id, modalities: { vision }, media_marker: '<__media__>', build_info: 'b9999-fake' });
    },
    'GET /models': (_req, res) => json(res, {
        object: 'list',
        data: router.models.map(({ id }) => ({
          id,
          object: 'model',
          // What it was trained with, as the real one says.
          context_length: 131072,
          status: { value: states.get(id) ?? 'unloaded', args: [], ...(failed.has(id) ? { failed: true, exit_code: 1 } : {}) },
          architecture: { input_modalities: vision ? ['text', 'image'] : ['text'], output_modalities: ['text'] },
        })),
      }),
    'POST /tokenize': async (req, res) => {
      const b = await readJson(req);
      if (await routed(req, res, b.model)) json(res, { tokens: String(b.content ?? '').split(/\s+/).filter(Boolean).map(() => 1) });
    },
    'POST /completion': async (req, res) => {
      const b = await readJson(req);
      if (!(await routed(req, res, b.model))) return;
      requests.push(b);
      await stream(req, res, (t) => `data: ${JSON.stringify({ content: t, stop: false })}\n\n`, `data: ${JSON.stringify({ content: '', stop: true, stop_type: 'eos' })}\n\n`);
    },
  };

  const routes = { kobold, openai, horde, llamacpp, novelai }[kind];

  const server = http.createServer((req, res) => {
    const path = (req.url ?? '/').split('?')[0];
    if (Date.now() < loadedAt) return req.destroy();
    if (req.method === 'GET' && path === '/__requests') return json(res, { requests, aborted });
    const status = kind === 'horde' && path.match(/^\/api\/v2\/generate\/text\/status\/([\w-]+)$/);
    if (status) return hordeStatus(req, res, status[1]);
    const route = `${req.method} ${path}`;
    const handler = Object.hasOwn(routes, route) ? routes[route] : undefined;
    if (typeof handler !== 'function') return json(res, { error: 'not found' }, 404);
    Promise.resolve(handler(req, res)).catch(() => res.destroy());
  });

  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(options.port ?? 0, '127.0.0.1', resolve);
  });
  const { port } = /** @type {import('node:net').AddressInfo} */ (server.address());

  return {
    url: `http://127.0.0.1:${port}`,
    port,
    requests,
    aborted,
    loads,
    setReply: (r) => (reply = r),
    setReplies: (r) => (next = [...r]),
    setDelay: (ms) => (delayMs = ms),
    setPolls: (n) => (polls = n),
    setModels: (list) => (models = list),
    restart: (files, now) => {
      admin.files = files;
      loaded = files.find((f) => f.file === now) ?? files[0];
      startedAt = Date.now();
    },
    failLoad: (n) => (failAt = loads.length + n),
    setOwner: (o) => (owner = o),
    close: () =>
      new Promise((resolve) => {
        server.closeAllConnections();
        server.close(() => resolve());
      }),
  };
}

function arg(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 && process.argv[i + 1] ? process.argv[i + 1] : fallback;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const kind = arg('kind', 'kobold');
  if (kind !== 'kobold' && kind !== 'openai' && kind !== 'horde' && kind !== 'llamacpp' && kind !== 'novelai') {
    console.error(`Unknown --kind ${kind}. Use kobold, openai, horde, llamacpp or novelai.`);
    process.exit(2);
  }
  const fake = await startFakeModel({
    kind,
    port: Number(arg('port', kind === 'openai' ? '5002' : '5001')),
    reply: arg('reply', DEFAULT_REPLY),
    delayMs: Number(arg('delay-ms', '40')),
    vision: process.argv.includes('--vision'),
    admin: process.argv.includes('--admin')
      ? {
          files: [
            { file: 'small.kcpps', model: 'Small-7B', context: 4096 },
            { file: 'big.gguf', model: 'big', context: 16384 },
          ],
          loadMs: 3000,
        }
      : undefined,
  });
  const address = kind === 'openai' ? `${fake.url}/v1` : fake.url;
  console.log(`Fake ${kind} model server at ${address}. Add it under Connections. Ctrl+C stops it.`);
}
