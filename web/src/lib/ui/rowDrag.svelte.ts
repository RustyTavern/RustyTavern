// SPDX-License-Identifier: AGPL-3.0-or-later
// Dragging a row of a list by its handle, with a mouse, a pen or a finger:
// the handle captures the pointer and the row under it is the drop target.
// Rows are siblings that say their place in `data-row`.

export class RowDrag {
  /** The row that moves and the one it would go before. */
  now = $state<{ from: number; over: number } | null>(null);
  private list: Element | null = null;

  /** `drop` gets the row and the place to put it before; the end is one past the last. */
  constructor(private readonly drop: (from: number, before: number) => void) {}

  /** The attributes of the handle of the row at `i`. */
  handle(i: number) {
    return {
      onpointerdown: (e: PointerEvent) => {
        const el = e.currentTarget as HTMLElement;
        el.setPointerCapture(e.pointerId);
        this.list = el.closest('[data-row]')?.parentElement ?? null;
        this.now = { from: i, over: i };
        e.preventDefault();
      },
      onpointermove: (e: PointerEvent) => this.move(e),
      onpointerup: () => this.end(),
      onpointercancel: () => (this.now = null),
    };
  }

  private move(e: PointerEvent): void {
    if (!this.now) return;
    const el = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>('[data-row]');
    if (!el || el.parentElement !== this.list) return;
    const i = Number(el.dataset.row);
    const box = el.getBoundingClientRect();
    this.now.over = e.clientY > box.top + box.height / 2 ? i + 1 : i;
  }

  private end(): void {
    if (!this.now) return;
    const { from, over } = this.now;
    this.now = null;
    if (over !== from && over !== from + 1) this.drop(from, over);
  }
}
