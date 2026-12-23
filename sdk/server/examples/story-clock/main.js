// SPDX-License-Identifier: MIT OR Apache-2.0

// The panel of the story clock. The clock itself runs on the server
// (src/lib.rs), so it also moves when no tab is open.

/** @type {import('../../../ui').Activate} */
export default async function activate(rt) {
  const panel = rt.ui.panel({ id: 'clock', title: 'Story clock' });

  let latest = 0;
  // A change is being saved, or its error is on screen.
  let editing = false;

  async function show(route = 'time', input = null) {
    // Answers can come back in another order: only the newest call draws.
    const own = ++latest;
    editing = route === 'set';
    let view;
    try {
      const { time } = await rt.server.call(route, input);
      if (own !== latest) return;
      editing = false;
      view = [{ type: 'input', key: 'time', label: 'Time in the story', value: time, onChange: (value) => show('set', { time: value }) }];
    } catch (e) {
      if (own !== latest) return;
      view = [
        { type: 'text', text: e.message, tone: 'error' },
        { type: 'button', label: 'Try again', onClick: () => show() },
      ];
    }
    await panel.render(view);
  }

  rt.chat.onOpen(({ chatId }) => (chatId === null ? undefined : show()));
  rt.storage.onChange(() => (editing ? undefined : show()));
  await show();
}
