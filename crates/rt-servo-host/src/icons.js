// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs in every page of the Servo window before the page's own scripts.
// Servo 0.9 draws an inline SVG from its markup alone, so `currentColor` has
// no color to refer to and comes out black (#1102). This writes the real color
// into each icon. Delete it when a Servo update passes tests/icons.rs without
// it. Also run by e2e/tests/servo-icons.spec.ts.
(() => {
  // Changes nothing to look at, and only makes the events that `paint` waits
  // for: the animation starts whenever an icon is shown, and the transition
  // ends after every change of its color, whatever the reason (hover, a class,
  // a theme). Not a user style sheet of the window, because those crash
  // Servo 0.9.
  const EVENTS = `
    @keyframes rt-icon-shown { from { outline-offset: 0; } to { outline-offset: 0; } }
    svg[data-icon] { animation: rt-icon-shown 1ms !important; transition: color 1ms !important; }`;
  const converted = new Map();
  let pixel;
  let last = 0;

  /** The SVG part of Servo knows rgb(), but not color(), oklch() and others. */
  function plain(color) {
    if (color.startsWith('rgb')) return color;
    if (!converted.has(color)) {
      pixel ??= Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d');
      pixel.clearRect(0, 0, 1, 1);
      pixel.fillStyle = color;
      pixel.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = pixel.getImageData(0, 0, 1, 1).data;
      converted.set(color, `rgba(${r}, ${g}, ${b}, ${a / 255})`);
    }
    return converted.get(color);
  }

  function paint(icon) {
    const color = plain(getComputedStyle(icon).color);
    if (icon.getAttribute('stroke') === color) return;
    // Servo keeps one drawing for all icons with the same markup and throws it
    // away when one of them changes, which would blank the others.
    icon.dataset.drawing ??= String(++last);
    icon.setAttribute('stroke', color);
  }

  const onEvent = ({ target }) => {
    if (target instanceof Element && target.matches('svg[data-icon]')) paint(target);
  };

  // New icons get their color before Servo draws them. Waiting for the event
  // would show them black first, and changing an icon while Servo still draws
  // it can leave the window waiting for that drawing.
  new MutationObserver((changes) => {
    for (const { addedNodes } of changes) {
      for (const node of addedNodes) {
        if (!(node instanceof Element)) continue;
        if (node.matches('svg[data-icon]')) paint(node);
        else node.querySelectorAll('svg[data-icon]').forEach(paint);
      }
    }
  }).observe(document, { childList: true, subtree: true });

  addEventListener('DOMContentLoaded', () => {
    const style = document.createElement('style');
    style.textContent = EVENTS;
    document.head.append(style);
  });
  addEventListener('animationstart', onEvent, true);
  addEventListener('transitionend', onEvent, true);
})();
