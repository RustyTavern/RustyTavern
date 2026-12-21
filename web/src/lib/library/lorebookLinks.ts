// SPDX-License-Identifier: AGPL-3.0-or-later
// Which lorebooks a character or a chat uses and what the user may change
// about each (PRM-09). Pure, so the rules are unit tested apart from the
// screens that show them.

/** A book as one chat sees it: `GET /api/chats/{id}/lorebooks`. */
export interface ChatBook {
  id: number;
  name: string;
  priority: number;
  /** `global`, `character:<id>`, `group:<id>` or `chat`. */
  source: string;
  active: boolean;
}

/** One attachment row: `GET /api/lorebooks/attachments?scope=`. */
export interface LinkView {
  lorebook_id: number;
  name: string;
  scope: string;
  mode: 'on' | 'off' | 'none';
  priority: number | null;
  book_priority: number;
  rev: number;
}

export interface BookSummary {
  id: number;
  name: string;
  priority: number;
}

export type SourceKind = 'global' | 'character' | 'group' | 'chat';

/** One line in a list of books that apply. */
export interface Row {
  id: number;
  name: string;
  source: SourceKind;
  /** The priority in use: the attachment's, else the book's own. */
  priority: number;
  /** The book's own priority, shown when no attachment sets one. */
  bookPriority: number;
  /** The attachment this screen can edit, if the book comes from one here. */
  link: LinkView | null;
  /** `false` when the chat turned the book off. */
  active: boolean;
  /** The chat may turn this book off or back on: it comes from a wider scope. */
  canToggle: boolean;
}

export function sourceKind(source: string): SourceKind {
  const k = source.split(':')[0];
  return k === 'character' || k === 'group' || k === 'chat' ? k : 'global';
}

/** The attachment of `book` in `scope`, whatever its mode; its rev is the next base_rev. */
export function linkIn(links: LinkView[], book: number, scope: string): LinkView | null {
  return links.find((l) => l.lorebook_id === book && l.scope === scope) ?? null;
}

/** The base revision for the next change to `book` in `scope`. */
export function baseRev(links: LinkView[], book: number, scope: string): number {
  return linkIn(links, book, scope)?.rev ?? 0;
}

/**
 * The rows for a chat. Books attached to the chat, or to its group when
 * there is one, can be edited here; books from a character or the global
 * list can only be turned off for this chat.
 */
export function chatRows(books: ChatBook[], links: LinkView[], chatId: number, groupId: number | null): Row[] {
  const chatScope = `chat:${chatId}`;
  return books.map((b) => {
    const source = sourceKind(b.source);
    const on = (scope: string) => {
      const l = linkIn(links, b.id, scope);
      return l && l.mode === 'on' ? l : null;
    };
    const link = source === 'chat' ? on(chatScope) : source === 'group' && groupId !== null ? on(`group:${groupId}`) : null;
    return {
      id: b.id,
      name: b.name,
      source,
      priority: b.priority,
      bookPriority: link?.book_priority ?? b.priority,
      link,
      active: b.active,
      canToggle: source !== 'chat',
    };
  });
}

/**
 * The rows for a character: the global books first, then the books
 * attached to the character. A book in both shows once, as the
 * character's, since that is the attachment the editor can change.
 */
export function characterRows(globals: number[], books: BookSummary[], links: LinkView[]): Row[] {
  const attached = links.filter((l) => l.mode === 'on');
  const rows: Row[] = [];
  for (const id of globals) {
    if (attached.some((l) => l.lorebook_id === id)) continue;
    const b = books.find((x) => x.id === id);
    // A trashed global book no longer applies.
    if (!b) continue;
    rows.push({ id, name: b.name, source: 'global', priority: b.priority, bookPriority: b.priority, link: null, active: true, canToggle: false });
  }
  for (const l of attached) {
    rows.push({
      id: l.lorebook_id,
      name: l.name,
      source: 'character',
      priority: l.priority ?? l.book_priority,
      bookPriority: l.book_priority,
      link: l,
      active: true,
      canToggle: false,
    });
  }
  return rows.sort((a, b) => b.priority - a.priority);
}

/** Books that can still be attached: not already in the list. */
export function attachable(books: BookSummary[], rows: Row[]): BookSummary[] {
  const taken = new Set(rows.filter((r) => r.link || r.source !== 'global').map((r) => r.id));
  return books.filter((b) => !taken.has(b.id)).sort((a, b) => a.name.localeCompare(b.name));
}

/**
 * Reads a priority field: an empty field clears the attachment's priority
 * (`null`), anything else must be a whole number. `undefined` means the
 * text is not a priority and nothing is sent.
 */
export function parsePriority(raw: string): number | null | undefined {
  const s = raw.trim();
  if (s === '') return null;
  const n = Number(s);
  return Number.isInteger(n) ? n : undefined;
}
