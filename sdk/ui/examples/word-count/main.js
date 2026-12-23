// SPDX-License-Identifier: MIT OR Apache-2.0
// A sample extension: a panel, a message button, a slash command, a stored
// setting and a request to the model.

// @ts-check

/** @param {string} text */
const count = (text) => text.split(/\s+/).filter(Boolean).length;

/** @type {import('../../index').Activate} */
export default async function activate(rt) {
  const panel = rt.ui.panel({ id: 'stats', title: 'Word count' });

  const state = {
    /** Saved on the server, so it is the same on every device. */
    mineOnly: (await rt.storage.get('mine-only')) === true,
    /** @type {{ messages: number, words: number, longest: string } | null} */
    stats: null,
    /** @type {import('../../index').ModelJob | null} */
    topics: null,
  };

  /** Every message of a chat, a page at a time. @param {number} [chatId] */
  async function read(chatId) {
    const messages = [];
    /** @type {number | null | undefined} */
    let from;
    do {
      const page = await rt.chat.history({ chatId, from, dir: 'before', limit: 200 });
      messages.unshift(...page.messages);
      from = page.prev;
    } while (from !== null);
    return messages.filter((m) => !state.mineOnly || m.author === 'user');
  }

  /** @param {number} [chatId] */
  async function update(chatId) {
    if (chatId === undefined && !(await rt.chat.current())) state.stats = null;
    else {
      const messages = await read(chatId);
      const longest = messages.reduce((a, m) => Math.max(a, count(m.text)), 0);
      state.stats = {
        messages: messages.length,
        words: messages.reduce((a, m) => a + count(m.text), 0),
        longest: `${longest} words`,
      };
    }
    await draw();
  }

  async function setMineOnly(/** @type {boolean} */ on) {
    await rt.storage.set('mine-only', on);
    state.mineOnly = on;
    await update();
  }

  async function askTopics() {
    const chat = await rt.chat.current();
    if (!chat) return;
    const text = (await read(chat.id)).map((m) => `${m.name}: ${m.text}`).join('\n').slice(-8000);
    const job = await rt.model.ask({
      chatId: chat.id,
      messages: [{ role: 'user', content: `List the three main topics of this chat, one per line.\n\n${text}` }],
      maxTokens: 200,
      label: 'Topics',
    });
    await follow(job);
  }

  /** Shows a job now and again when it is done. @param {import('../../index').ModelJob} job */
  async function follow(job) {
    state.topics = job;
    await draw();
    state.topics = await rt.model.wait(job.id);
    await draw();
  }

  async function clearTopics() {
    if (state.topics) await rt.model.used(state.topics.id);
    state.topics = null;
    await draw();
  }

  /** @returns {import('../../index').ViewNode[]} */
  function topics() {
    const job = state.topics;
    if (!job) return [{ type: 'button', label: 'Ask the model for topics', onClick: askTopics }];
    if (['queued', 'running', 'waiting'].includes(job.status)) {
      return [
        { type: 'text', text: 'Writing…', tone: 'muted' },
        { type: 'button', label: 'Stop', onClick: () => rt.model.cancel(job.id) },
      ];
    }
    return [
      job.error ? { type: 'text', text: job.error, tone: 'error' } : { type: 'text', text: job.text || 'No answer.' },
      { type: 'button', label: 'Clear', onClick: clearTopics },
    ];
  }

  function draw() {
    const { stats } = state;
    return panel.render([
      stats
        ? { type: 'list', items: [{ title: 'Messages', text: String(stats.messages) }, { title: 'Words', text: String(stats.words) }, { title: 'Longest message', text: stats.longest }] }
        : { type: 'text', text: 'Open a chat to count its words.', tone: 'muted' },
      { type: 'toggle', label: 'Count only my messages', value: state.mineOnly, onChange: setMineOnly },
      { type: 'section', title: 'Topics', children: topics() },
    ]);
  }

  await rt.ui.messageAction({
    id: 'count',
    label: 'Count words',
    icon: 'info',
    async run({ chatId, messageId }) {
      const message = (await rt.chat.history({ chatId, from: messageId, dir: 'before', limit: 1 })).messages[0];
      if (message) await rt.ui.toast(`${count(message.text)} words`);
    },
  });

  await rt.ui.slashCommand({
    name: 'wordcount',
    help: 'Count the words in this chat',
    async run(_, { chatId }) {
      await update(chatId);
      if (state.stats) await rt.ui.toast(`${state.stats.words} words in ${state.stats.messages} messages`);
    },
  });

  rt.chat.onOpen(() => update());
  rt.chat.onChange(({ chatId }) => update(chatId));
  await update();

  // A request goes on when the tab closes. Pick up one nobody has seen yet.
  const [waiting] = await rt.model.list();
  if (waiting) void follow(waiting);
}
