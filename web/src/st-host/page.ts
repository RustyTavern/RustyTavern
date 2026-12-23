// SPDX-License-Identifier: AGPL-3.0-or-later
// The parts of SillyTavern's page that extensions put things in, by the ids
// they look for (ANCHORS in modules.ts), and what is on the page itself:
// drawers that open and close, and the latest messages.

import DOMPurify from 'dompurify';
import $ from 'jquery';
import { type Labels, fault } from './port';
import * as s from './state';
import { fill } from './template';

/** How many of the latest messages the page shows. */
const SHOWN = 50;

const heading = (text: string) => {
  const h = document.createElement('h2');
  h.textContent = text;
  return h;
};

export function build(labels: Labels, messages: boolean): void {
  document.body.innerHTML = `
    <section id="movingDivs"></section>
    <section class="rt-menu"><div id="extensionsMenu" class="list-group"></div></section>
    <section class="rt-settings"><div id="extensions_settings"></div><div id="extensions_settings2"></div></section>
    <section class="rt-messages"><div id="chat"></div></section>
    <template id="zoomed_avatar_template"><div class="zoomed_avatar"></div></template>
    <div id="message_template" hidden>
      <div class="mes">
        <div class="mes_head"><b class="name_text"></b><div class="mes_buttons"><div class="extraMesButtons"></div></div></div>
        <div class="mes_text"></div>
      </div>
    </div>`;
  document.querySelector('.rt-menu')!.prepend(heading(labels.menu));
  document.querySelector('.rt-settings')!.prepend(heading(labels.settings));
  const list = document.querySelector<HTMLElement>('.rt-messages')!;
  list.prepend(heading(labels.messages));
  list.hidden = !messages;

  // Through jQuery, so an extension's handler inside the header can stop it.
  $(document).on('click', '.inline-drawer-toggle', function () {
    const drawer = $(this).closest('.inline-drawer');
    const content = drawer.find('.inline-drawer-content').first();
    content.toggle();
    drawer.find('.inline-drawer-icon').first().toggleClass('closed', !content.is(':visible'));
  });
}

/** Fills a copy of the template, which extensions add their buttons to. */
function draw(i: number): HTMLElement {
  const el = document.querySelector('#message_template .mes')!.cloneNode(true) as HTMLElement;
  const m = s.chat[i]!;
  el.setAttribute('mesid', String(i));
  el.setAttribute('is_user', String(m.is_user));
  el.setAttribute('is_system', String(m.is_system));
  el.querySelector('.name_text')!.textContent = m.name;
  el.querySelector('.mes_text')!.textContent = m.mes;
  return el;
}

export function drawChat(): void {
  const first = Math.max(0, s.chat.length - SHOWN);
  document.querySelector('#chat')!.replaceChildren(...s.chat.slice(first).map((_, i) => draw(first + i)));
}

/** Draws one message, without what the extension added to it. */
export function drawMessage(i: number): void {
  const chat = document.querySelector('#chat')!;
  const old = chat.querySelector(`:scope > .mes[mesid="${i}"]`);
  if (old) old.querySelector('.mes_text')!.textContent = s.chat[i]!.mes;
  else if (i === s.chat.length - 1) chat.append(draw(i));
  while (chat.childElementCount > SHOWN) chat.firstElementChild!.remove();
}

/** One of the extension's own HTML files, with its placeholders filled in. */
export async function renderExtensionTemplateAsync(path: string, name: string, data: Record<string, unknown> = {}, sanitize = true): Promise<string> {
  const res = await fetch(`scripts/extensions/${path}/${name}.html`);
  if (!res.ok) throw fault(`there is no template ${path}/${name}.html`);
  const html = fill(await res.text(), data);
  return sanitize ? DOMPurify.sanitize(html) : html;
}
