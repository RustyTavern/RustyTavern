// SPDX-License-Identifier: AGPL-3.0-or-later
// The card creator (EXT-15): an interview, drafts per field, a preview, a
// test chat and a check of the finished card. A normal sandboxed extension:
// it uses nothing but the SDK in sdk/ui.
//
// Everything lives in the extension's storage and every tab shows it, so a
// closed tab loses nothing. A request to the model is written down in the
// draft before it is sent. Whichever tab sees its answer files it, once.

// @ts-check

/** @typedef {import('../../sdk/ui').ViewNode} ViewNode */
/** @typedef {import('../../sdk/ui').ModelJob} ModelJob */

/**
 * @typedef {{ token: string, at: number, kind: 'card' | 'field' | 'questions' | 'review' | 'reply', what: string, field?: string, side?: number, round?: string }} Asked
 * @typedef {{ text: string, side: number, round: string }} Version
 * @typedef {{ text: string, before: string | null, versions: Version[], tell: string, rounds: number }} Field
 * @typedef {{ concept: string, name: string, tone: string, setting: string, pov: string, length: string }} Idea
 * @typedef {{ field: string, problem: string, fix: string }} Finding
 * @typedef {{
 *   made: number, deletedAt: number | null, idea: Idea, questions: { q: string, a: string }[], versus: boolean,
 *   fields: Record<string, Field>, asked: Asked[], error: string, findings: Finding[] | null, saved: number | null,
 * }} Draft
 * @typedef {{ messages: { who: 'user' | 'char', text: string }[], say: string, user: string, asked: Asked[], error: string, deletedAt: number | null }} Chat
 */

// ---- what a card has ---------------------------------------------------------

/** What the model is asked to write, in card order. `sent`: part of every prompt of a chat. */
const PARTS = [
  { key: 'name', label: 'Name', sent: false, lines: 1, ask: 'Their name and nothing else.' },
  { key: 'description', label: 'Description', sent: true, lines: 10, ask: 'Who they are: age, looks, past, work, habits, what they want and what stands in the way. Facts and details a scene can use, not praise.' },
  { key: 'personality', label: 'Personality', sent: true, lines: 4, ask: 'How they think, talk and react, in a few sentences. Include a real flaw and something about them that does not fit the rest.' },
  { key: 'scenario', label: 'Scenario', sent: true, lines: 4, ask: 'Where and when the chat begins, how {{user}} and {{char}} know each other, and what is at stake. Two to four sentences.' },
  { key: 'first_mes', label: 'First message', sent: false, lines: 10, ask: 'The message that opens the chat, written as {{char}}. Set the scene through what they do and say, and end where {{user}} has a reason to answer. Never decide what {{user}} says, does or feels.' },
  { key: 'mes_example', label: 'Example messages', sent: true, lines: 8, ask: 'Two short exchanges that show how they talk. Put <START> on a line of its own before each one, and begin every message with {{user}}: or {{char}}:' },
  { key: 'creator_notes', label: 'Notes for readers', sent: false, lines: 3, ask: 'One or two sentences for someone deciding whether to chat with them. The model never sees these.' },
  { key: 'tags', label: 'Tags', sent: false, lines: 1, ask: 'Three to eight short tags, separated by commas.' },
];
const EXPECTED = ['name', 'description', 'personality', 'scenario', 'first_mes', 'mes_example'];
const GREETING = 'greeting.';
const MAX_GREETINGS = 5;

const TONES = ['Any', 'Warm', 'Funny', 'Dramatic', 'Dark', 'Romantic', 'Mysterious', 'Adventurous', 'Quiet and everyday'];
const POVS = [
  { value: 'third-past', label: 'Third person, past tense' },
  { value: 'third-present', label: 'Third person, present tense' },
  { value: 'first-present', label: 'First person, present tense' },
  { value: 'first-past', label: 'First person, past tense' },
];
/** Words for the whole card, and room for the answer in tokens. */
const MEDIUM = { label: 'Medium', words: 700, room: 2200 };
const LENGTHS = /** @type {Record<string, typeof MEDIUM>} */ ({
  short: { label: 'Short', words: 350, room: 1200 },
  medium: MEDIUM,
  long: { label: 'Long', words: 1300, room: 4000 },
});
const STEPS = [
  { key: 'idea', label: 'Idea' },
  { key: 'card', label: 'Card' },
  { key: 'preview', label: 'Preview' },
  { key: 'test', label: 'Test chat' },
  { key: 'check', label: 'Check' },
];

const DAY = 24 * 60 * 60;
/** A deleted draft can come back for this long. */
const KEEP_DELETED = 30 * DAY;
/** A request nobody can find this long after it was written down never arrived. */
const LOST_AFTER = 60_000;
/** Messages of a test chat the model gets. */
const MAX_TEST_MESSAGES = 40;

const partOf = (/** @type {string} */ key) =>
  PARTS.find((p) => p.key === key) ??
  (key.startsWith(GREETING)
    ? { key, label: `Another greeting ${key.slice(GREETING.length)}`, sent: false, lines: 8, ask: 'Another message that could open the chat instead of the first one: a different place, time or mood. Written as {{char}}, ending where {{user}} has a reason to answer. Never decide what {{user}} says, does or feels.' }
    : null);

/** @returns {Field} */
const emptyField = () => ({ text: '', before: null, versions: [], tell: '', rounds: 0 });

/** @returns {Draft} */
const emptyDraft = () => ({
  made: Date.now(),
  deletedAt: null,
  idea: { concept: '', name: '', tone: 'Any', setting: '', pov: 'third-past', length: 'medium' },
  questions: [],
  versus: false,
  fields: Object.fromEntries(PARTS.map((p) => [p.key, emptyField()])),
  asked: [],
  error: '',
  findings: null,
  saved: null,
});

/** @returns {Chat} */
const emptyChat = () => ({ messages: [], say: '', user: 'Alex', asked: [], error: '', deletedAt: null });

/** The keys of a draft's fields in card order; greetings follow the first message. */
export function keysOf(/** @type {Draft} */ d) {
  const greetings = Object.keys(d.fields).filter((k) => k.startsWith(GREETING)).sort();
  return PARTS.flatMap((p) => (p.key === 'first_mes' ? [p.key, ...greetings] : [p.key]));
}

const textOf = (/** @type {Draft} */ d, /** @type {string} */ key) => (d.fields[key]?.text ?? '').trim();
const titleOf = (/** @type {Draft} */ d) => (textOf(d, 'name') || d.idea.name.trim() || d.idea.concept.trim().split('\n')[0]?.slice(0, 60) || 'New character').slice(0, 100);
export const tagsOf = (/** @type {string} */ text) => [...new Set(text.split(/[,\n]/).map((x) => x.trim().replace(/^#|\.$/g, '')).filter(Boolean))];

/** The card as the app takes it: only what the user chose or wrote. */
export function cardOf(/** @type {Draft} */ d) {
  return {
    name: textOf(d, 'name'),
    description: textOf(d, 'description'),
    personality: textOf(d, 'personality'),
    scenario: textOf(d, 'scenario'),
    first_mes: textOf(d, 'first_mes'),
    mes_example: textOf(d, 'mes_example'),
    alternate_greetings: keysOf(d).filter((k) => k.startsWith(GREETING)).map((k) => textOf(d, k)).filter(Boolean),
    creator_notes: textOf(d, 'creator_notes'),
    tags: tagsOf(textOf(d, 'tags')),
  };
}

// ---- reading what the model wrote ----------------------------------------------

/** Takes off what models put around an answer. */
function tidy(/** @type {string} */ text) {
  const fenced = /^\s*```[^\n]*\n([\s\S]*?)\n?```\s*$/.exec(text);
  return (fenced ? fenced[1] ?? '' : text).trim();
}

/** The text of one field, from an answer that should hold nothing else. */
export function readField(/** @type {string} */ key, /** @type {string} */ answer) {
  const marked = readParts(answer).find((p) => p.key === key);
  let text = marked ? marked.text : tidy(answer);
  const label = partOf(key)?.label ?? '';
  if (label && text.toLowerCase().startsWith(`${label.toLowerCase()}:`)) text = text.slice(label.length + 1).trim();
  if (key === 'name') text = (text.split('\n')[0] ?? '').replace(/^["'*\s]+|["'*\s.]+$/g, '');
  return text;
}

/**
 * Splits an answer at its [[markers]]. Small models decorate them, so
 * `**[[Name]]**` and `## [[name]]: Mara` count too.
 */
export function readParts(/** @type {string} */ answer) {
  const marker = /^[ \t>*_#-]*\[\[[ \t]*([\w .]+?)[ \t]*\]\][ \t*_:]*/gm;
  const text = answer.replace(/^\s*```[^\n]*$/gm, '');
  /** @type {{ key: string, text: string }[]} */
  const parts = [];
  const found = [...text.matchAll(marker)];
  found.forEach((m, i) => {
    const said = (m[1] ?? '').toLowerCase().replace(/ /g, '_');
    const key = PARTS.find((p) => p.key === said || p.label.toLowerCase().replace(/ /g, '_') === said)?.key ?? said;
    const body = text.slice(m.index + m[0].length, found[i + 1]?.index).trim();
    if (partOf(key) && body) parts.push({ key, text: body });
  });
  return parts;
}

export function readQuestions(/** @type {string} */ answer) {
  return tidy(answer)
    .split('\n')
    .map((l) => l.replace(/^[\s\d.)*#-]+/, '').replace(/\*+$/, '').trim())
    .filter((l) => l.includes('?'))
    .slice(0, 5);
}

/** What a check found; `null` when the answer cannot be read. */
export function readFindings(/** @type {string} */ answer) {
  const found = readParts(answer).map(({ key, text }) => {
    const [problem = '', fix = ''] = text.replace(/^[\s*]*problem[\s*]*:[\s*]*/i, '').split(/\n?[\s*]*fix[\s*]*:[\s*]*/i);
    return { field: key, problem: problem.trim(), fix: fix.trim() };
  }).filter((f) => f.problem);
  if (found.length) return found.slice(0, 20);
  return /^\W*(ok|okay|no problems?)\b/i.test(tidy(answer)) ? [] : null;
}

// ---- asking the model ------------------------------------------------------------

const WRITER = 'You write character cards for roleplay chats between a person ({{user}}) and a character played by a language model ({{char}}). Write {{char}} and {{user}} in curly braces instead of their names, except in the name itself. Be specific, avoid stock phrases, and keep every part consistent with the others. Write in the language the idea is written in.';

/** Two versions are only worth comparing when they differ. */
const ANGLES = ['Take the idea at its word and make it feel real through ordinary, concrete details.', 'Take a less expected angle on the idea: surprise the reader while staying true to it.'];

function brief(/** @type {Draft} */ d) {
  const i = d.idea;
  const lines = [`Idea: ${i.concept.trim()}`];
  if (i.name.trim()) lines.push(`Name: ${i.name.trim()}`);
  if (i.tone !== 'Any') lines.push(`Tone: ${i.tone}`);
  if (i.setting.trim()) lines.push(`Setting: ${i.setting.trim()}`);
  lines.push(`Messages of {{char}} are written in: ${POVS.find((p) => p.value === i.pov)?.label ?? i.pov}`);
  for (const { q, a } of d.questions) if (a.trim()) lines.push(`${q} ${a.trim()}`);
  return lines.join('\n');
}

const written = (/** @type {Draft} */ d, skip = '') =>
  keysOf(d)
    .filter((k) => k !== skip && textOf(d, k))
    .map((k) => `[[${k}]]\n${textOf(d, k)}`)
    .join('\n\n');

export function askForCard(/** @type {Draft} */ d, side = 0) {
  const { words, room } = LENGTHS[d.idea.length] ?? MEDIUM;
  const form = PARTS.map((p) => `[[${p.key}]]\n(${p.ask})`).join('\n\n');
  const angle = d.versus ? `\n\n${ANGLES[side]}` : '';
  return {
    maxTokens: room,
    messages: [
      { role: /** @type {const} */ ('system'), content: WRITER },
      {
        role: /** @type {const} */ ('user'),
        content: `${brief(d)}\n\nWrite the whole card, about ${words} words in total. Answer in exactly this form: each marker in double square brackets on its own line, then your text in place of the note in round brackets.${angle}\n\n${form}`,
      },
    ],
  };
}

export function askForField(/** @type {Draft} */ d, /** @type {string} */ key, side = 0, tell = '') {
  const part = partOf(key);
  const rest = written(d, key);
  const now = textOf(d, key);
  const content = [
    brief(d),
    rest && `The rest of the card so far:\n\n${rest}`,
    now && `The ${part?.label} as it is now:\n\n${now}`,
    `Write ${now ? 'a new version of ' : ''}the part "${part?.label}". ${part?.ask}`,
    tell.trim() && `What to do differently: ${tell.trim()}`,
    d.versus && (now ? 'The reader will compare it with the version above and keep the better one, so make it better and clearly different.' : ANGLES[side]),
    'Answer with the text of this part only.',
  ];
  return {
    maxTokens: Math.max(400, Math.round((LENGTHS[d.idea.length] ?? MEDIUM).room / 2)),
    messages: [
      { role: /** @type {const} */ ('system'), content: WRITER },
      { role: /** @type {const} */ ('user'), content: content.filter(Boolean).join('\n\n') },
    ],
  };
}

const askForQuestions = (/** @type {Draft} */ d) => ({
  maxTokens: 400,
  messages: [
    { role: /** @type {const} */ ('system'), content: 'You interview someone who wants to create a character for a roleplay chat. You ask about what would shape the character most and is still open. You write in the language of their idea.' },
    { role: /** @type {const} */ ('user'), content: `${brief(d)}\n\nAsk me four short questions about this character, one per line. Do not ask about anything I already said. Answer with the questions only.` },
  ],
});

const askForReview = (/** @type {Draft} */ d) => ({
  maxTokens: 1200,
  messages: [
    { role: /** @type {const} */ ('system'), content: 'You check character cards for roleplay chats. You report real problems only: facts that contradict each other, things a chat needs that are missing, and text that speaks or acts for {{user}}.' },
    {
      role: /** @type {const} */ ('user'),
      content: `${written(d)}\n\nReport each problem in this form, beginning with the marker of the part to change:\n\n[[scenario]]\nProblem: what is wrong, in one sentence\nFix: what to change, in one sentence\n\nIf there are no problems, answer OK.`,
    },
  ],
});

/** Puts the names in, as a chat does. */
const named = (/** @type {string} */ text, /** @type {string} */ char, /** @type {string} */ user) => text.replace(/\{\{char\}\}/gi, () => char).replace(/\{\{user\}\}/gi, () => user);

export function askForReply(/** @type {Draft} */ d, /** @type {Chat} */ c) {
  const card = cardOf(d);
  const char = card.name || 'Character';
  const about = [
    `Write the next message of {{char}} in a roleplay chat with {{user}}. Stay in character. Write in: ${POVS.find((p) => p.value === d.idea.pov)?.label}. Never write for {{user}}.`,
    card.description,
    card.personality && `Personality: ${card.personality}`,
    card.scenario && `Scenario: ${card.scenario}`,
    card.mes_example && `How {{char}} talks:\n${card.mes_example}`,
  ];
  return {
    maxTokens: 500,
    messages: [
      { role: /** @type {const} */ ('system'), content: named(about.filter(Boolean).join('\n\n'), char, c.user) },
      ...c.messages.slice(-MAX_TEST_MESSAGES).map((m) => ({ role: m.who === 'user' ? /** @type {const} */ ('user') : /** @type {const} */ ('assistant'), content: named(m.text, char, c.user) })),
    ],
  };
}

// ---- filing answers -----------------------------------------------------------------

/** Puts an answer to a draft's request in its place. */
export function fileAnswer(/** @type {Draft} */ d, /** @type {Asked} */ a, /** @type {string} */ answer) {
  const offer = (/** @type {string} */ key, /** @type {string} */ text) => {
    const f = d.fields[key];
    if (!f || !text) return;
    // What was on offer before this round makes room only now, so a request
    // that fails takes nothing away.
    const round = a.round ?? a.token;
    const rivals = f.versions.filter((v) => v.round === round);
    // The same text again is nothing to choose from.
    if (text !== f.text.trim() && !rivals.some((v) => v.text === text)) f.versions = [...rivals, { text, side: a.side ?? 0, round }].sort((x, y) => x.side - y.side);
  };
  if (a.kind === 'card') {
    const parts = readParts(answer);
    for (const p of parts) offer(p.key, p.key === 'name' ? readField('name', p.text) : p.text);
    if (!parts.length && tidy(answer)) {
      offer('description', tidy(answer));
      d.error = 'The model did not mark the parts of the card, so everything it wrote is under Description.';
    } else if (!parts.length) d.error = 'The model answered with nothing. Try again, or choose another model.';
  } else if (a.kind === 'field' && a.field) {
    const text = readField(a.field, answer);
    if (text) offer(a.field, text);
    else d.error = 'The model answered with nothing. Try again, or choose another model.';
  } else if (a.kind === 'questions') {
    const asked = readQuestions(answer).filter((q) => !d.questions.some((x) => x.q === q));
    // Answers already given stay; questions left empty make room.
    if (asked.length) d.questions = [...d.questions.filter((x) => x.a.trim()), ...asked.map((q) => ({ q, a: '' }))];
    else d.error = 'The model asked nothing new. You can write the card now.';
  } else if (a.kind === 'review') {
    d.findings = readFindings(answer);
    if (!d.findings) d.error = `The check could not be read. The model wrote: ${tidy(answer).slice(0, 1000) || 'nothing'}`;
  }
}

/** Takes a version as the text of its field. */
export function choose(/** @type {Field} */ f, /** @type {string} */ text) {
  if (f.text.trim() && f.text !== text) f.before = f.text;
  f.text = text;
  f.versions = [];
  f.tell = '';
  f.rounds += 1;
}

// ---- storage ---------------------------------------------------------------------------

/**
 * The extension's records, the same in every tab. `change` shows at once and
 * is saved right after. When another tab or device was faster, the change is
 * made again on top of theirs, so its function must only depend on what it
 * is given.
 * @param {import('../../sdk/ui').Storage} storage
 * @param {() => void} changed
 */
export function records(storage, changed) {
  /** @type {Map<string, { base: any, ops: ((v: any) => void)[], stale: boolean, busy: Promise<void> | null }>} */
  const all = new Map();
  let failing = '';
  const copy = (/** @type {any} */ v) => (v === null ? null : structuredClone(v));
  const at = (/** @type {string} */ key) => {
    let r = all.get(key);
    if (!r) all.set(key, (r = { base: null, ops: [], stale: false, busy: null }));
    return r;
  };
  const after = (/** @type {any} */ base, /** @type {((v: any) => void)[]} */ ops) => {
    const v = copy(base);
    if (v !== null) for (const op of ops) op(v);
    return v;
  };

  /** One request at a time per record, so a revision always belongs to `base`. */
  function save(/** @type {string} */ key) {
    const r = at(key);
    return (r.busy ??= (async () => {
      await null;
      while (r.stale || r.ops.length) {
        try {
          if (r.stale) {
            r.stale = false;
            r.base = await storage.get(key).catch((e) => ((r.stale = true), Promise.reject(e)));
            // Deleted for good somewhere else: there is nothing left to change.
            if (r.base === null) r.ops = [];
          } else {
            const ops = [...r.ops];
            const next = after(r.base, ops);
            if (JSON.stringify(next) !== JSON.stringify(r.base)) await storage.set(key, next, next.deletedAt ? { expiresInSeconds: KEEP_DELETED } : {});
            r.base = next;
            r.ops.splice(0, ops.length);
          }
          failing = '';
        } catch (e) {
          const err = /** @type {import('../../sdk/ui').ExtensionError} */ (e);
          if (err.code === 'conflict') r.stale = true;
          else {
            failing = err.message;
            changed();
            await new Promise((ok) => setTimeout(ok, 3000));
          }
        }
        changed();
      }
      // Right after the last look at the list, so no change falls between.
      r.busy = null;
    })());
  }

  storage.onChange(({ collection, key }) => {
    if (collection !== undefined) return;
    at(key).stale = true;
    void save(key);
  });

  return {
    /** Why the last write failed, while it is being tried again. */
    failing: () => failing,
    async load() {
      for (const [key, value] of Object.entries(await storage.list())) at(key).base = value;
    },
    /** @returns {any} */
    get(/** @type {string} */ key) {
      const r = all.get(key);
      return r ? after(r.base, r.ops) : null;
    },
    keys: (/** @type {string} */ prefix) => [...all.keys()].filter((k) => k.startsWith(prefix) && all.get(k)?.base != null),
    /** Resolves when it is saved. */
    change(/** @type {string} */ key, /** @type {(v: any) => void} */ op) {
      at(key).ops.push(op);
      changed();
      return save(key);
    },
    async create(/** @type {string} */ key, /** @type {any} */ value) {
      await storage.set(key, value);
      const r = at(key);
      if (r.base === null) r.base = value;
    },
  };
}

// ---- the extension -----------------------------------------------------------------------

const token = () => Math.random().toString(36).slice(2, 8).padEnd(6, '0');
const ended = (/** @type {ModelJob} */ j) => !['queued', 'running', 'waiting'].includes(j.status);
/** The end of a request's label says which request it is, so its answer is found again after a reload. */
const tokenOf = (/** @type {ModelJob} */ j) => / · ([a-z0-9]{6})$/.exec(j.label)?.[1] ?? '';

/** @type {import('../../sdk/ui').Activate} */
export default async function activate(rt) {
  const panel = rt.ui.panel({ id: 'creator', title: 'Card creator', library: true });
  const beside = rt.ui.panel({ id: 'preview', title: 'Card preview' });
  const tokens = rt.model.estimateTokens;

  /** What this tab shows. */
  const view = { open: '', step: 'idea' };
  /** Token of a request to its job, once known. */
  const jobs = /** @type {Map<string, number>} */ (new Map());
  /** Tokens Stop was pressed for before their job was known. */
  const stopped = /** @type {Set<string>} */ (new Set());

  let drawing = false;
  function draw() {
    if (drawing) return;
    drawing = true;
    setTimeout(() => {
      drawing = false;
      // A view the app refuses, such as one with too long a text, must not stop the rest.
      Promise.all([panel.render(whole()), beside.render(aside())]).catch((e) => console.error(e));
    }, 0);
  }

  const store = records(rt.storage, () => {
    draw();
    lookForOthers();
  });
  const draft = (id = view.open) => /** @type {Draft | null} */ (store.get(`draft.${id}`));
  const chat = (id = view.open) => /** @type {Chat} */ (store.get(`chat.${id}`) ?? emptyChat());
  const change = (/** @type {(d: Draft) => void} */ op, id = view.open) => store.change(`draft.${id}`, op);
  const changeChat = (/** @type {(c: Chat) => void} */ op, id = view.open) => store.change(`chat.${id}`, op);

  function show(/** @type {string} */ id, step = 'idea') {
    view.open = id;
    view.step = step;
    draw();
    // Only where to start next time, so losing a race with another tab is fine.
    rt.storage.set('place', { ...view }).catch(() => rt.storage.get('place').catch(() => null));
  }

  // ---- requests ----

  const holders = () => [...store.keys('draft.'), ...store.keys('chat.')];
  const holderOf = (/** @type {string} */ t) => holders().find((key) => store.get(key)?.asked.some((/** @type {Asked} */ a) => a.token === t));

  /**
   * Writes a request down, then sends it.
   * @param {string} key
   * @param {Omit<Asked, 'token' | 'at'>} what
   * @param {{ messages: import('../../sdk/ui').ModelRequest['messages'], maxTokens: number }} request
   */
  async function ask(key, what, request) {
    /** @type {Asked} */
    const a = { ...what, token: token(), at: Date.now() };
    // Known before it is saved, so this tab does not take it for another's.
    jobs.set(a.token, 0);
    await store.change(key, (v) => {
      v.asked.push(a);
      v.error = '';
    });
    try {
      const job = await rt.model.ask({ ...request, label: `${a.what} · ${a.token}` });
      void follow(job, a.token);
    } catch (e) {
      const why = e instanceof Error ? e.message : String(e);
      await drop(key, a.token, `${a.what}: ${why}`);
    }
  }

  const drop = (/** @type {string} */ key, /** @type {string} */ t, /** @type {string} */ why) =>
    store.change(key, (v) => {
      if (!v.asked.some((/** @type {Asked} */ a) => a.token === t)) return;
      v.asked = v.asked.filter((/** @type {Asked} */ a) => a.token !== t);
      v.error = why;
    });

  async function follow(/** @type {ModelJob} */ job, /** @type {string} */ t) {
    jobs.set(t, job.id);
    let done = job;
    try {
      // A cancel that fails is not the end: the wait below fails too when offline, and the next look tries again.
      if (stopped.has(t) && !ended(job)) await rt.model.cancel(job.id).catch(() => undefined);
      if (!ended(job)) done = await rt.model.wait(job.id);
    } catch {
      // Offline. It is looked up again like a request of another tab.
      jobs.delete(t);
      return lookForOthers();
    }
    stopped.delete(t);
    const key = holderOf(t);
    if (key) {
      await store.change(key, (v) => {
        const a = v.asked.find((/** @type {Asked} */ x) => x.token === t);
        if (!a) return;
        v.asked = v.asked.filter((/** @type {Asked} */ x) => x !== a);
        if (done.status === 'cancelled') return;
        if (done.status !== 'done') v.error = `${a.what} failed: ${done.error ?? 'the server stopped while the model was writing.'}`;
        else if (a.kind !== 'reply') fileAnswer(v, a, done.text);
        else if (tidy(done.text)) v.messages.push({ who: 'char', text: tidy(done.text) });
        else v.error = 'The model answered with nothing. Try again.';
      });
    }
    // Only now, so a tab that closes before this line loses no answer.
    await rt.model.used(done.id).catch(() => undefined);
  }

  /** Requests another tab made: that tab may be gone before the answer comes. */
  let looking = false;
  function lookForOthers() {
    if (looking || !unknown().length) return;
    looking = true;
    setTimeout(async () => {
      try {
        for (const job of await rt.model.list()) {
          const t = tokenOf(job);
          if (t && !jobs.has(t) && holderOf(t)) void follow(job, t);
        }
        for (const { key, a } of unknown()) {
          if (Date.now() - a.at > LOST_AFTER) await drop(key, a.token, `${a.what}: this request did not reach the server. Ask again.`);
        }
      } catch {
        // Offline; the next round tries again.
      }
      looking = false;
      lookForOthers();
    }, 2000);
  }
  const unknown = () => holders().flatMap((key) => store.get(key).asked.filter((/** @type {Asked} */ a) => !jobs.has(a.token)).map((/** @type {Asked} */ a) => ({ key, a })));

  async function stop(/** @type {string} */ key, /** @type {Asked[]} */ asked) {
    for (const a of asked) {
      const id = jobs.get(a.token);
      if (id) await rt.model.cancel(id);
      // The server has not said its id yet: `follow` cancels it then.
      else stopped.add(a.token);
    }
  }

  // ---- what the buttons do ----

  async function start() {
    const id = `${Date.now().toString(36)}${token()}`;
    await store.create(`chat.${id}`, emptyChat());
    await store.create(`draft.${id}`, emptyDraft());
    show(id);
  }

  async function remove(/** @type {string} */ id, /** @type {number | null} */ when) {
    if (when && view.open === id) show('');
    await Promise.all([change((d) => void (d.deletedAt = when), id), changeChat((c) => void (c.deletedAt = when), id)]);
  }

  async function writeCard() {
    const d = draft();
    if (!d) return;
    show(view.open, 'card');
    const key = `draft.${view.open}`;
    const round = token();
    await Promise.all((d.versus ? [0, 1] : [0]).map((side) => ask(key, { kind: 'card', what: d.versus ? `Card, version ${'AB'[side]}` : 'Card', side, round }, askForCard(d, side))));
  }

  async function writeField(/** @type {string} */ field, tell = '') {
    const d = draft();
    if (!d) return;
    const label = partOf(field)?.label ?? field;
    const key = `draft.${view.open}`;
    const round = token();
    const sides = d.versus && !textOf(d, field) ? [0, 1] : [0];
    await Promise.all(sides.map((side) => ask(key, { kind: 'field', what: sides.length > 1 ? `${label}, version ${'AB'[side]}` : label, field, side, round }, askForField(d, field, side, tell))));
  }

  async function addGreeting() {
    const d = draft();
    if (!d) return;
    const free = Array.from({ length: MAX_GREETINGS }, (_, i) => `${GREETING}${i + 1}`).find((k) => !d.fields[k]);
    if (free) await change((x) => void (x.fields[free] ??= emptyField()));
  }

  async function save() {
    const d = draft();
    if (!d) return;
    const id = view.open;
    const how = await rt.characters.save(cardOf(d), { key: id });
    const when = Date.now();
    if (how) await change((x) => void (x.saved = when), id);
  }

  async function reply() {
    const d = draft();
    if (d) await ask(`chat.${view.open}`, { kind: 'reply', what: 'Test reply' }, askForReply(d, chat()));
  }

  const greetingsOf = (/** @type {Draft} */ d) => {
    const c = cardOf(d);
    return [c.first_mes, ...c.alternate_greetings].filter(Boolean);
  };

  async function restart(/** @type {string} */ greeting) {
    await stop(`chat.${view.open}`, chat().asked);
    await changeChat((c) => {
      c.messages = greeting ? [{ who: 'char', text: greeting }] : [];
      c.error = '';
      c.asked = [];
    });
  }

  async function say() {
    const c = chat();
    const text = c.say.trim();
    if (!text || c.asked.length) return;
    const d = draft();
    const opening = d && !c.messages.length ? greetingsOf(d)[0] : undefined;
    void changeChat((x) => {
      if (opening && !x.messages.length) x.messages.push({ who: 'char', text: opening });
      x.messages.push({ who: 'user', text });
      x.say = '';
    });
    await reply();
  }

  async function sayAgain() {
    void changeChat((x) => void (x.messages.at(-1)?.who === 'char' && x.messages.length > 1 && x.messages.pop()));
    await reply();
  }

  // ---- views ----

  /** @returns {ViewNode} */
  const muted = (/** @type {string} */ text) => ({ type: 'text', text, tone: 'muted' });
  /** @returns {ViewNode} */
  const button = (/** @type {string} */ label, /** @type {() => void | Promise<void>} */ onClick, more = {}) => ({ type: 'button', key: label, label, onClick, ...more });
  const count = (/** @type {number} */ n) => (n === 1 ? '1 token' : `${n} tokens`);

  /** @returns {ViewNode} */
  const problems = (/** @type {string} */ error) => ({
    type: 'row',
    children: [...(error ? [/** @type {ViewNode} */ ({ type: 'text', text: error, tone: 'error' })] : []), ...(store.failing() ? [/** @type {ViewNode} */ ({ type: 'text', text: `Not saved yet, trying again: ${store.failing()}`, tone: 'error' })] : [])],
  });

  /** @returns {ViewNode} */
  function waiting(/** @type {string} */ key, /** @type {Asked[]} */ asked) {
    if (!asked.length) return { type: 'row', children: [] };
    return { type: 'row', children: [muted(`Writing: ${asked.map((a) => a.what).join('; ')}…`), button('Stop', () => stop(key, asked), { key: `stop-${asked[0]?.token}` })] };
  }

  /** @returns {ViewNode[]} */
  function whole() {
    const d = draft();
    if (!d || d.deletedAt) return home();
    const key = `draft.${view.open}`;
    const step = STEPS.some((s) => s.key === view.step) ? view.step : 'idea';
    const body = { idea, card, preview: previewStep, test, check }[/** @type {'idea'} */ (step)];
    return [
      { type: 'row', children: [button('All drafts', () => show('')), { type: 'heading', text: titleOf(d) }] },
      { type: 'row', children: STEPS.map((s) => button(s.label, () => show(view.open, s.key), { tone: s.key === step ? 'primary' : 'normal' })) },
      problems(d.error),
      waiting(key, d.asked),
      ...body(d),
    ];
  }

  /** @returns {ViewNode[]} */
  function home() {
    const all = store.keys('draft.').map((k) => ({ id: k.slice(6), d: /** @type {Draft} */ (store.get(k)) })).sort((a, b) => b.d.made - a.d.made);
    const kept = all.filter((x) => !x.d.deletedAt);
    const gone = all.filter((x) => x.d.deletedAt);
    const line = (/** @type {Draft} */ d) => {
      const done = EXPECTED.filter((k) => textOf(d, k)).length;
      return `${done} of ${EXPECTED.length} main parts done${d.saved ? ', card saved' : ''}`;
    };
    return [
      muted('Describe an idea, and your model helps you turn it into a character card. Drafts are kept here until you delete them.'),
      problems(''),
      { type: 'row', children: [button('New character', start, { tone: 'primary' })] },
      { type: 'list', items: kept.map(({ id, d }) => ({ title: titleOf(d), text: line(d), children: [button('Open', () => show(id, EXPECTED.some((k) => d.fields[k]?.text || d.fields[k]?.versions.length) ? 'card' : 'idea'), { key: `open-${id}` }), button('Delete', () => remove(id, Date.now()), { key: `delete-${id}`, tone: 'danger' })] })) },
      ...(gone.length ? [/** @type {ViewNode} */ ({ type: 'section', title: 'Deleted drafts', children: [muted('Each is kept for 30 days.'), { type: 'list', items: gone.map(({ id, d }) => ({ title: titleOf(d), children: [button('Restore', () => remove(id, null), { key: `restore-${id}` })] })) }] })] : []),
    ];
  }

  /** @returns {ViewNode[]} */
  function idea(/** @type {Draft} */ d) {
    const set = (/** @type {keyof Idea} */ k) => (/** @type {string} */ v) => change((x) => void (x.idea[k] = v));
    const ready = !!d.idea.concept.trim();
    const again = PARTS.some((p) => textOf(d, p.key));
    const asking = d.asked.some((a) => a.kind === 'questions');
    const busy = d.asked.some((a) => a.kind === 'card');
    return [
      { type: 'input', key: 'concept', label: 'Who do you have in mind?', placeholder: 'A lighthouse keeper who has not slept since the war', value: d.idea.concept, multiline: true, rows: 4, live: true, onChange: set('concept') },
      { type: 'input', key: 'name', label: 'Name, if you have one', value: d.idea.name, live: true, onChange: set('name') },
      { type: 'input', key: 'setting', label: 'Setting', placeholder: 'A storm-worn coast, 1920s', value: d.idea.setting, live: true, onChange: set('setting') },
      { type: 'select', key: 'tone', label: 'Tone', value: d.idea.tone, options: TONES.map((x) => ({ value: x, label: x })), onChange: set('tone') },
      { type: 'select', key: 'pov', label: 'They write in', value: d.idea.pov, options: POVS, onChange: set('pov') },
      { type: 'select', key: 'length', label: 'Length of the card', value: d.idea.length, options: Object.entries(LENGTHS).map(([value, { label }]) => ({ value, label })), onChange: set('length') },
      {
        type: 'section',
        title: 'Questions',
        children: [
          muted('Your model can ask about what is still open. Answer what you like and leave the rest.'),
          ...d.questions.map(({ q, a }) => /** @type {ViewNode} */ ({ type: 'input', key: `q-${q.slice(0, 200)}`, label: q.slice(0, 200), value: a, live: true, onChange: (v) => change((x) => x.questions.forEach((y) => void (y.q === q && (y.a = v)))) })),
          { type: 'row', children: [button(d.questions.length ? 'Ask me more' : 'Ask me questions', () => ask(`draft.${view.open}`, { kind: 'questions', what: 'Questions' }, askForQuestions(draft() ?? d)), { key: 'questions', disabled: !ready || asking })] },
        ],
      },
      versusToggle(d),
      { type: 'row', children: [button(again ? 'Write the whole card again' : 'Write the card', writeCard, { key: 'write', tone: 'primary', disabled: !ready || busy })] },
      ...(again ? [muted('What you have stays until you choose something else.')] : []),
    ];
  }

  /** @returns {ViewNode} */
  const versusToggle = (/** @type {Draft} */ d) => ({ type: 'toggle', key: 'versus', label: 'Head-to-head: two versions compete each round, and you pick the winner', value: d.versus, onChange: (on) => change((x) => void (x.versus = on)) });

  /** @returns {ViewNode[]} */
  function card(/** @type {Draft} */ d) {
    const open = keysOf(d).filter((k) => d.fields[k]?.versions.length === 1);
    const greetings = keysOf(d).filter((k) => k.startsWith(GREETING)).length;
    return [
      { type: 'row', children: [totals(d)] },
      versusToggle(d),
      {
        type: 'row',
        children: d.versus || !open.length ? [] : [button('Use all new versions', () => change((x) => open.forEach((k) => x.fields[k]?.versions.length === 1 && choose(x.fields[k], x.fields[k].versions[0]?.text ?? ''))), { key: 'use-all', tone: 'primary' })],
      },
      ...keysOf(d).map((k) => fieldView(d, k)),
      { type: 'row', children: [button('Add another greeting', addGreeting, { disabled: greetings >= MAX_GREETINGS }), button('Save the card…', save, { key: 'save', disabled: !textOf(d, 'name') })] },
    ];
  }

  /** @returns {ViewNode} */
  function fieldView(/** @type {Draft} */ d, /** @type {string} */ k) {
    const part = partOf(k);
    const f = d.fields[k] ?? emptyField();
    const asked = d.asked.filter((a) => a.field === k || (a.kind === 'card' && !k.startsWith(GREETING)));
    const label = part?.label ?? k;
    const has = !!f.text.trim();
    const edit = (/** @type {(f: Field) => void} */ op) => change((x) => void (x.fields[k] && op(x.fields[k])));
    const fight = d.versus && f.versions.length + (has ? 1 : 0) > 1;
    const lines = part?.lines ?? 4;
    /** @type {ViewNode[]} */
    const versions = f.versions.map((v, i) => {
      const two = f.versions.length > 1;
      const name = two ? `Version ${'AB'[v.side]}` : fight ? 'Challenger' : 'New version';
      const pick = two ? `Pick version ${'AB'[v.side]}` : fight ? 'Pick the challenger' : 'Use this';
      return { type: 'section', title: name, children: [{ type: 'text', text: v.text.slice(0, 20_000) }, muted(count(tokens(v.text))), { type: 'row', children: [button(pick, () => edit((x) => choose(x, v.text)), { key: `use-${i}`, tone: 'primary' })] }] };
    });
    /** @type {ViewNode[]} */
    const controls = [];
    if (!asked.length) controls.push(button(has ? (d.versus ? 'Next round' : 'Redo') : f.versions.length ? 'Write it again' : 'Write it', () => writeField(k, draft()?.fields[k]?.tell), { key: 'redo', disabled: !d.idea.concept.trim() }));
    if (f.versions.length) controls.push(button(has ? 'Keep what I have' : f.versions.length > 1 ? 'Drop both' : 'Drop it', () => edit((x) => ((x.versions = []), void (has && (x.rounds += 1)))), { key: 'keep' }));
    if (f.before !== null) controls.push(button('Undo', () => edit((x) => { const now = x.text; x.text = x.before ?? ''; x.before = now; }), { key: 'undo' }));
    if (k.startsWith(GREETING)) controls.push(button('Remove', () => change((x) => void delete x.fields[k]), { key: 'remove', tone: 'danger' }));
    return {
      type: 'section',
      title: `${label}${has ? ` · ${count(tokens(f.text))}` : ''}${d.versus && f.rounds ? ` · round ${f.rounds + 1}` : ''}`,
      children: [
        { type: 'input', key: 'text', label: f.versions.length && has ? `${label} now` : label, value: f.text, live: true, multiline: lines > 1, ...(lines > 1 ? { rows: has ? lines : 2 } : {}), onChange: (v) => edit((x) => void (x.text = v)) },
        { type: 'row', children: versions },
        { type: 'row', children: asked.length ? [muted('Writing…')] : [] },
        { type: 'row', children: has || f.versions.length ? [{ type: 'input', key: 'tell', label: `What should change in ${label.toLowerCase()}?`, placeholder: 'Older, and less friendly', value: f.tell, live: true, onChange: (v) => edit((x) => void (x.tell = v)) }] : [] },
        { type: 'row', children: controls },
      ],
    };
  }

  /** @returns {ViewNode} */
  function totals(/** @type {Draft} */ d) {
    const always = PARTS.filter((p) => p.sent).reduce((n, p) => n + tokens(textOf(d, p.key)), 0);
    const all = keysOf(d).reduce((n, k) => n + tokens(textOf(d, k)), 0);
    return muted(`About ${count(all)} in all, ${always} of them sent with every message.`);
  }

  /** @returns {ViewNode[]} */
  function preview(/** @type {Draft} */ d) {
    const c = cardOf(d);
    const undecided = keysOf(d).filter((k) => d.fields[k]?.versions.length);
    const filled = (/** @type {string} */ text) => named(text, c.name || 'Character', 'you').slice(0, 20_000);
    return [
      { type: 'heading', text: c.name || 'No name yet' },
      { type: 'row', children: c.tags.slice(0, 30).map((x) => ({ type: 'badge', text: x.slice(0, 100) })) },
      { type: 'row', children: c.creator_notes ? [muted(c.creator_notes)] : [] },
      totals(d),
      { type: 'row', children: undecided.length ? [{ type: 'text', text: `New versions wait for your choice and are not part of the card yet: ${undecided.map((k) => partOf(k)?.label).join(', ')}.` }] : [] },
      ...keysOf(d).filter((k) => !['name', 'tags', 'creator_notes'].includes(k) && textOf(d, k)).map((k) => /** @type {ViewNode} */ ({ type: 'section', title: `${partOf(k)?.label} · ${count(tokens(textOf(d, k)))}`, children: [{ type: 'text', text: filled(textOf(d, k)) }] })),
    ];
  }

  /** @returns {ViewNode[]} */
  function previewStep(/** @type {Draft} */ d) {
    const empty = EXPECTED.filter((k) => !textOf(d, k)).map((k) => partOf(k)?.label);
    return [
      ...preview(d),
      { type: 'row', children: empty.length ? [muted(`Still empty: ${empty.join(', ')}.`)] : [] },
      { type: 'row', children: [button('Save the card…', save, { key: 'save', tone: 'primary', disabled: !textOf(d, 'name') })] },
    ];
  }

  /** The panel to keep next to the creator on a wide screen. @returns {ViewNode[]} */
  function aside() {
    const d = draft();
    return d && !d.deletedAt ? preview(d) : [muted('Open a draft in the card creator to see its card here.')];
  }

  /** @returns {ViewNode[]} */
  function test(/** @type {Draft} */ d) {
    const c = chat();
    const name = textOf(d, 'name') || 'Character';
    if (!textOf(d, 'description') && !textOf(d, 'first_mes')) return [muted('Write or choose a description or a first message first. Then you can talk to the character here.')];
    const greetings = greetingsOf(d);
    const opening = greetings[0];
    const messages = c.messages.length || !opening ? c.messages : [{ who: 'char', text: opening }];
    const busy = c.asked.length > 0;
    const last = c.messages.at(-1);
    return [
      muted('This chat uses the card as it is now. It stays in this draft and never shows up in your chats or your library.'),
      { type: 'input', key: 'user', label: 'Your name in this chat', value: c.user, live: true, onChange: (v) => changeChat((x) => void (x.user = v.trim() || 'Alex')) },
      { type: 'list', items: messages.slice(-200).map((m) => ({ title: (m.who === 'user' ? c.user : name).slice(0, 200), text: named(m.text, name, c.user).slice(0, 20_000) })) },
      problems(c.error),
      waiting(`chat.${view.open}`, c.asked),
      { type: 'input', key: 'say', label: 'Message', value: c.say, multiline: true, rows: 3, live: true, onChange: (v) => changeChat((x) => void (x.say = v)) },
      {
        type: 'row',
        children: [
          button('Send', say, { tone: 'primary', disabled: busy }),
          button(last?.who === 'user' ? 'Ask for a reply' : 'Another reply', sayAgain, { key: 'again', disabled: busy || !c.messages.some((m) => m.who === 'user') }),
          ...(greetings.length ? greetings : ['']).map((g, i) => button(i ? `Start over with greeting ${i + 1}` : 'Start over', () => restart(g), { key: `restart-${i}` })),
        ],
      },
    ];
  }

  /** @returns {ViewNode[]} */
  function check(/** @type {Draft} */ d) {
    const empty = EXPECTED.filter((k) => !textOf(d, k));
    const busy = d.asked.some((a) => a.kind === 'review');
    const some = PARTS.some((p) => textOf(d, p.key));
    return [
      { type: 'section', title: 'Missing parts', children: empty.length ? [{ type: 'list', items: empty.map((k) => ({ title: partOf(k)?.label ?? k, children: [button('Write it', () => (show(view.open, 'card'), writeField(k)), { key: `write-${k}`, disabled: !d.idea.concept.trim() })] })) }] : [muted('None. Every main part has text.')] },
      {
        type: 'section',
        title: 'Contradictions and gaps',
        children: [
          muted('Your model reads the whole card and lists what does not fit together. Nothing changes until you choose a new version.'),
          { type: 'row', children: [button(d.findings ? 'Check again' : 'Check the card', () => ask(`draft.${view.open}`, { kind: 'review', what: 'Check' }, askForReview(draft() ?? d)), { key: 'check', tone: 'primary', disabled: busy || !some })] },
          ...(d.findings?.length === 0 ? [muted('No problems left.')] : []),
          {
            type: 'list',
            items: (d.findings ?? []).map((f) => {
              const done = (/** @type {Draft} */ x) => void (x.findings = (x.findings ?? []).filter((y) => y.field !== f.field || y.problem !== f.problem));
              const key = `${f.field}-${f.problem}`.slice(0, 200);
              return {
                title: partOf(f.field)?.label ?? f.field,
                text: f.fix ? `${f.problem}\nSuggestion: ${f.fix}` : f.problem,
                children: [
                  button('Write a new version', () => (void change(done), show(view.open, 'card'), writeField(f.field, `${f.problem} ${f.fix}`)), { key: `fix-${key}`, disabled: !d.fields[f.field] || !d.idea.concept.trim() }),
                  button('Dismiss', () => change(done), { key: `no-${key}` }),
                ],
              };
            }),
          },
        ],
      },
    ];
  }

  // The jobs first: a request is written down before it is sent, so each of
  // these is in what is read next, unless its answer was filed already.
  const before = await rt.model.list();
  await store.load();
  const place = /** @type {typeof view | null} */ (store.get('place'));
  if (place && draft(place.open)) Object.assign(view, place);
  for (const job of before) {
    const t = tokenOf(job);
    if (holderOf(t)) void follow(job, t);
    else if (ended(job)) await rt.model.used(job.id).catch(() => undefined);
  }
  await Promise.all([panel.render(whole()), beside.render(aside())]);
  lookForOthers();
}
