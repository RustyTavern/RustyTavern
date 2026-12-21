// SPDX-License-Identifier: AGPL-3.0-or-later

/** How long the stream must stay down before the banner shows. */
export const SHOW_AFTER_MS = 1000;
/** Once shown, the banner stays at least this long so it can be read. */
export const MIN_SHOWN_MS = 2500;

/**
 * Decides when the connection banner is on screen. A stream that drops and
 * comes back within a moment (a resume, an `online` event, the browser's own
 * retry) is not worth a banner; showing it for a few frames reads as a flash
 * nobody can read (#495). A banner that does show stays long enough to read.
 */
export class BannerTimer {
  private pending: ReturnType<typeof setTimeout> | undefined;
  private hiding: ReturnType<typeof setTimeout> | undefined;
  private shownAt = 0;
  private shown = false;
  private down = false;

  constructor(
    private readonly onChange: (shown: boolean) => void,
    private readonly showAfter = SHOW_AFTER_MS,
    private readonly minShown = MIN_SHOWN_MS,
  ) {}

  /** Reports whether the bad state (stream down) holds right now. */
  set(down: boolean): void {
    if (down === this.down) return;
    this.down = down;
    if (down) {
      clearTimeout(this.hiding);
      this.hiding = undefined;
      if (!this.shown && !this.pending) this.pending = setTimeout(() => this.show(), this.showAfter);
    } else {
      clearTimeout(this.pending);
      this.pending = undefined;
      if (this.shown) {
        const left = Math.max(0, this.shownAt + this.minShown - Date.now());
        this.hiding = setTimeout(() => this.hide(), left);
      }
    }
  }

  private show(): void {
    this.pending = undefined;
    this.shown = true;
    this.shownAt = Date.now();
    this.onChange(true);
  }

  private hide(): void {
    this.hiding = undefined;
    this.shown = false;
    this.onChange(false);
  }
}
