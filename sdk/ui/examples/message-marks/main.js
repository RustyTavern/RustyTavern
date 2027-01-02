// SPDX-License-Identifier: MIT OR Apache-2.0
// A sample message renderer. Messages come and go as the user scrolls, so
// all it keeps is what storage has, and `mount` can draw any message again.

// @ts-check

/** @param {string} text */
const count = (text) => text.split(/\s+/).filter(Boolean).length;

/** @type {import('../../index').Activate} */
export default async function activate(rt) {
  /** Marks by storage key, read once: a request for each message would be slow. */
  let marks = await rt.storage.list('mark.');
  /** Messages in view now. @type {Set<import('../../index').MessageSlot>} */
  const inView = new Set();

  /** @param {import('../../index').MessageSlot} slot */
  const key = (slot) => `mark.${slot.message.id}`;

  /** @param {import('../../index').MessageSlot} slot */
  function draw(slot) {
    const words = count(slot.message.shown);
    return slot.render([
      {
        type: 'row',
        children: [
          { type: 'badge', text: words === 1 ? '1 word' : `${words} words` },
          {
            type: 'toggle',
            label: 'Marked',
            value: marks[key(slot)] === true,
            onChange: (on) => (on ? rt.storage.set(key(slot), true) : rt.storage.delete(key(slot))),
          },
        ],
      },
    ]);
  }

  // Runs for its own writes too, on every tab and device.
  rt.storage.onChange(async () => {
    marks = await rt.storage.list('mark.');
    await Promise.all([...inView].map(draw));
  });

  await rt.ui.messageRenderer({
    id: 'marks',
    mount(slot) {
      inView.add(slot);
      return draw(slot);
    },
    update: draw,
    unmount(slot) {
      inView.delete(slot);
    },
  });
}
