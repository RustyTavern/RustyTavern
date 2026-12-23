// SPDX-License-Identifier: AGPL-3.0-or-later

/** The lists a message row is drawn from (docs/core-interfaces.md, section
 *  7). A feature adds a file to `actions/`, `tags/` or `parts/`, whose
 *  default export is one entry; nothing else needs an edit. */

import type { Component } from 'svelte';
import type { IconName } from '../../components/ui/Icon.svelte';
import type { Message } from '../api/types';
import type { ChatState } from './chat.svelte';

/** One row, as its entries see it. Read fields when needed instead of
 *  keeping them: the message changes while its text streams. */
export interface RowContext {
  readonly m: Message;
  readonly chat: ChatState;
  /** The newest message on this branch. */
  readonly isLast: boolean;
  /** The chat summary stands in for this message. */
  readonly covered: boolean;
  readonly editing: boolean;
  /** Text is on its way: the message is queued or streaming. */
  readonly streaming: boolean;
  startEdit(): void;
  /** Asks for this reply again with a change; false if it was refused. */
  revise(instruction: string): Promise<boolean>;
  /** Asks for another alternate reply to this message. */
  newSwipe(): void;
  /** Starts picking several messages, with this one picked. */
  startSelect(): void;
  /** Whether a tag's panel is open under the header, and opening it. */
  isOpen(tag: string): boolean;
  toggle(tag: string): void;
}

/** A button in the row's menu. The menu closes before `run`. */
export interface MessageAction {
  id: string;
  /** Smaller comes first. Leave gaps. */
  order: number;
  label(row: RowContext): string;
  icon(row: RowContext): IconName;
  danger?: boolean;
  /** For a toggle: whether it is on. */
  pressed?(row: RowContext): boolean;
  /** Always shown when left out. */
  shown?(row: RowContext): boolean;
  run(row: RowContext): void | Promise<void>;
}

type RowComponent = Component<{ row: RowContext }>;

/** A small label in the header: plain text, a button that opens a panel, or
 *  a component of its own. */
export interface MessageTag {
  id: string;
  order: number;
  shown(row: RowContext): boolean;
  text?(row: RowContext): string;
  title?(row: RowContext): string;
  tone?: 'warn' | 'err';
  /** Drawn instead of the text. */
  component?: RowComponent;
  /** Opens under the header; the tag becomes its button. */
  panel?: { component: RowComponent; shown?(row: RowContext): boolean };
}

/** Draws every part of one kind (`Message.parts`). */
export interface MessagePart {
  kind: string;
  order: number;
  component: RowComponent;
}

function sorted<T extends { order: number }>(files: Record<string, { default: T }>): T[] {
  return Object.values(files)
    .map((f) => f.default)
    .sort((a, b) => a.order - b.order);
}

export const messageActions = sorted(import.meta.glob<{ default: MessageAction }>('./actions/*.ts', { eager: true }));
export const messageTags = sorted(import.meta.glob<{ default: MessageTag }>('./tags/*.ts', { eager: true }));
export const messageParts = sorted(import.meta.glob<{ default: MessagePart }>('./parts/*.ts', { eager: true }));
