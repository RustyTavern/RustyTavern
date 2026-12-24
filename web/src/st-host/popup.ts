// SPDX-License-Identifier: AGPL-3.0-or-later
// SillyTavern's popups and toasts. A popup shows inside the island, never
// over the app; a toast is shown by the app, with the extension's name.

import type { Labels } from './port';
import { send } from './port';
import * as s from './state';

export const POPUP_TYPE = { TEXT: 1, CONFIRM: 2, INPUT: 3, DISPLAY: 4 } as const;
export const POPUP_RESULT = { AFFIRMATIVE: 1, NEGATIVE: 0, CANCELLED: null } as const;

export interface PopupOptions {
  /** A label, or false for no button. */
  okButton?: string | boolean;
  cancelButton?: string | boolean;
  rows?: number;
  onClosing?: (p: Popup) => unknown;
  onClose?: (p: Popup) => unknown;
}

type Content = string | Node | ArrayLike<Node>;
type Result = number | null;

const open: Popup[] = [];

export class Popup {
  static util = { popups: open };
  static show = {
    /** Resolves to the text, or null. */
    input: async (header: string | null, text: string | null, value = '', o: PopupOptions = {}): Promise<string | null> => {
      const got = await new Popup(titled(header, text), POPUP_TYPE.INPUT, value, o).show();
      return got ? String(got) : null;
    },
    confirm: async (header: string | null, text: string | null, o: PopupOptions = {}): Promise<Result> =>
      (await new Popup(titled(header, text), POPUP_TYPE.CONFIRM, '', o).show()) as Result,
    text: async (header: string | null, text: string | null, o: PopupOptions = {}): Promise<Result> => (await new Popup(titled(header, text), POPUP_TYPE.TEXT, '', o).show()) as Result,
  };

  readonly dlg = document.createElement('div');
  readonly content = document.createElement('div');
  readonly mainInput = document.createElement('textarea');
  result: Result | undefined;
  value: string | Result | false = null;
  private done: (v: unknown) => void = () => undefined;
  private closing = false;

  constructor(
    content: Content,
    readonly type: number,
    inputValue = '',
    private readonly o: PopupOptions = {},
  ) {
    const labels: Labels = s.info.labels;
    this.content.className = 'popup-content';
    if (typeof content === 'string') this.content.innerHTML = content;
    else this.content.append(...(content instanceof Node ? [content] : Array.from(content)));
    const box = document.createElement('div');
    box.className = 'popup';
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    box.tabIndex = -1;
    box.append(this.content);
    this.dlg.className = 'popup-back';
    this.dlg.append(box);
    if (type === POPUP_TYPE.INPUT) {
      this.mainInput.className = 'text_pole popup-input';
      this.mainInput.rows = o.rows ?? 1;
      this.mainInput.value = inputValue;
      box.append(this.mainInput);
    }
    const row = document.createElement('div');
    row.className = 'popup-controls';
    const button = (label: string | boolean | undefined, usual: string | null, result: Result, name: string) => {
      const text = typeof label === 'string' ? label : label === false ? null : (usual ?? (label ? labels.cancel : null));
      if (text === null) return;
      const b = document.createElement('button');
      b.className = `menu_button ${name}`;
      b.textContent = text;
      b.onclick = () => void this.complete(result);
      row.append(b);
    };
    const asks = type === POPUP_TYPE.CONFIRM;
    button(o.okButton, asks ? labels.yes : labels.ok, POPUP_RESULT.AFFIRMATIVE, 'popup-button-ok');
    button(o.cancelButton, asks ? labels.no : type === POPUP_TYPE.INPUT ? labels.cancel : null, POPUP_RESULT.NEGATIVE, 'popup-button-cancel');
    box.append(row);
    this.dlg.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') void this.complete(POPUP_RESULT.CANCELLED);
      else if (e.key === 'Enter' && !e.shiftKey && e.target === this.mainInput) {
        e.preventDefault();
        void this.complete(POPUP_RESULT.AFFIRMATIVE);
      }
    });
  }

  /** Shows it at once: extensions fill in its fields right after the call. */
  show(): Promise<unknown> {
    document.body.append(this.dlg);
    open.push(this);
    (this.type === POPUP_TYPE.INPUT ? this.mainInput : (this.dlg.firstElementChild as HTMLElement)).focus();
    return new Promise((resolve) => (this.done = resolve));
  }

  async complete(result: Result): Promise<void> {
    if (this.closing) return;
    this.closing = true;
    this.result = result;
    this.value = this.type !== POPUP_TYPE.INPUT ? result : result === POPUP_RESULT.AFFIRMATIVE ? this.mainInput.value : result === POPUP_RESULT.NEGATIVE ? false : null;
    try {
      if ((await this.o.onClosing?.(this)) === false) return void (this.closing = false);
      // Its fields are still there for onClose to read.
      await this.o.onClose?.(this);
    } catch (e) {
      console.error(e);
    }
    this.dlg.remove();
    open.splice(open.indexOf(this), 1);
    this.done(this.value);
  }

  completeAffirmative = () => this.complete(POPUP_RESULT.AFFIRMATIVE);
  completeNegative = () => this.complete(POPUP_RESULT.NEGATIVE);
  completeCancelled = () => this.complete(POPUP_RESULT.CANCELLED);
}

function titled(header: string | null, text: string | null): Node[] {
  const out: HTMLElement[] = [];
  for (const [tag, html] of [
    ['h3', header],
    ['div', text],
  ] as const) {
    if (!html) continue;
    const el = document.createElement(tag);
    el.innerHTML = html;
    out.push(el);
  }
  return out;
}

export function callGenericPopup(content: Content, type: number, inputValue = '', o: PopupOptions = {}): Promise<unknown> {
  return new Popup(content, type, inputValue, o).show();
}

type Kind = 'info' | 'error';
const show = (kind: Kind) => (message: unknown, title?: unknown) => {
  const text = [title, message].filter((x) => x).join(': ');
  if (text) send('st.toast', { kind, text: text.slice(0, 300) });
  return {};
};

/** Each one goes by itself, so there is nothing to clear. */
export const toastr = { options: {}, info: show('info'), success: show('info'), warning: show('error'), error: show('error'), clear: () => undefined, remove: () => undefined };
