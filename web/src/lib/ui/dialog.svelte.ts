// SPDX-License-Identifier: AGPL-3.0-or-later
// In-app replacements for confirm() and prompt(). Browser dialogs freeze the
// page, cannot be styled, are suppressed in some webviews and cannot be
// tested. The question is rendered by DialogHost; callers just await.

export interface AskOptions {
  /** Label of the confirm button; defaults to "Confirm". */
  confirm?: string;
  /** Text input: the starting value. */
  value?: string;
  /** Text input: the field label. */
  label?: string;
  /** A question with more than yes: the answers, the first one suggested. */
  choices?: { value: string; label: string }[];
}

export interface Ask extends AskOptions {
  id: number;
  kind: 'confirm' | 'text' | 'choice';
  message: string;
  answer: (v: boolean | string | null) => void;
}

class Dialogs {
  // One at a time; later questions wait their turn.
  queue = $state.raw<Ask[]>([]);
  private next = 1;

  get current(): Ask | undefined {
    return this.queue[0];
  }

  private ask<T>(kind: Ask['kind'], message: string, o: AskOptions): Promise<T> {
    return new Promise((resolve) => {
      const a: Ask = {
        ...o,
        id: this.next++,
        kind,
        message,
        answer: (v) => {
          this.queue = this.queue.filter((x) => x !== a);
          resolve(v as T);
        },
      };
      this.queue = [...this.queue, a];
    });
  }

  confirm(message: string, o: AskOptions = {}): Promise<boolean> {
    return this.ask<boolean>('confirm', message, o);
  }

  /** The trimmed text, or null when cancelled or left empty. */
  async text(message: string, o: AskOptions = {}): Promise<string | null> {
    const v = await this.ask<string | null>('text', message, o);
    const s = v?.trim();
    return s ? s : null;
  }

  /** The value picked, or null when closed. */
  choice<T extends string>(message: string, choices: { value: T; label: string }[]): Promise<T | null> {
    return this.ask<T | null>('choice', message, { choices });
  }
}

export const dialogs = new Dialogs();
export const askConfirm = (message: string, o?: AskOptions) => dialogs.confirm(message, o);
export const askChoice = <T extends string>(message: string, choices: { value: T; label: string }[]) => dialogs.choice(message, choices);
export const askText = (message: string, o?: AskOptions) => dialogs.text(message, o);
