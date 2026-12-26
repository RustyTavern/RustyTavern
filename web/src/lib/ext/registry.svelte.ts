// SPDX-License-Identifier: AGPL-3.0-or-later
// What running extensions added to the app: panels, message renderers and
// actions, slash commands. Small on purpose, because the chat reads it on every
// start; the host that fills it loads only when an extension is on.

import type { IconName } from '../../components/ui/Icon.svelte';
import type { CardFields, Message } from '../api/types';
import type { CommandSpec } from '../chat/commands';
import type { Node } from './validate';

export interface Owner {
  /** The extension's id. */
  extension: string;
  /** Its name, for people. */
  by: string;
}

export interface Panel extends Owner {
  id: string;
  title: string;
  /** Which render this is; goes back with every press. */
  view: number;
  nodes: Node[];
  /** The library has a button for it. */
  library?: boolean;
  /** Drawn by the extension's own island instead of from `nodes`. */
  island?: boolean;
}

export interface Action extends Owner {
  id: string;
  label: string;
  icon: IconName;
}

/** Draws something under messages; `rows.svelte.ts` has what is in view. */
export interface Renderer extends Owner {
  id: string;
}

/** What the user did with a card. */
export type Handed = 'added' | 'updated' | 'downloaded' | null;

/** A card an extension handed over, while the user decides what to do with it. */
export interface Handover extends Owner {
  card: CardFields;
  /** Names the card within its extension, to find the character it was saved as. */
  key: string | undefined;
  done: (how: Handed) => void;
}

export interface Command extends Owner, CommandSpec {}

/** A reply this device asks for. */
export interface Ask {
  chatId: number;
  kind: 'new' | 'swipe' | 'continue' | 'impersonate';
  /** The message it writes again or continues. */
  target: number | undefined;
}

/** `reload`: a full access extension that was turned off or updated still runs until the page is loaded again. */
export type Status = { state: 'starting' | 'running' | 'reload' } | { state: 'stopped'; why: string };

type Run = (extension: string, target: string, data: Record<string, unknown>) => Promise<unknown>;

class Registry {
  panels = $state.raw<Panel[]>([]);
  renderers = $state.raw<Renderer[]>([]);
  actions = $state.raw<Action[]>([]);
  commands = $state.raw<Command[]>([]);
  handover = $state.raw<Handover | null>(null);
  status = $state.raw<Record<string, Status>>({});
  /** Hands a press to the extension; rejects with its error. Set by the host. */
  run: Run = () => Promise.resolve();
  /** Starts an extension that stopped. Set by the host. */
  restart: (id: string) => void = () => undefined;

  /** Lets extensions add to the prompt before a reply is asked for. Set while an island runs. */
  beforeReply: ((ask: Ask) => Promise<void>) | null = null;
  /** A message the user wrote on this device is stored. Set while an island runs. */
  sent: ((m: Message) => void) | null = null;

  panel(extension: string, id: string): Panel | undefined {
    return this.panels.find((p) => p.extension === extension && p.id === id);
  }

  /** Ends the question about a card. */
  settle(how: Handed): void {
    const h = this.handover;
    this.handover = null;
    h?.done(how);
  }

  setStatus(id: string, s: Status | null): void {
    const { [id]: _, ...rest } = this.status;
    this.status = s ? { ...rest, [id]: s } : rest;
  }

  /** Forgets everything an extension added. */
  clear(extension: string): void {
    const others = (x: Owner) => x.extension !== extension;
    this.panels = this.panels.filter(others);
    this.renderers = this.renderers.filter(others);
    this.actions = this.actions.filter(others);
    this.commands = this.commands.filter(others);
    if (this.handover?.extension === extension) this.settle(null);
  }
}

export const registry = new Registry();
