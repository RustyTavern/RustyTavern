// SPDX-License-Identifier: AGPL-3.0-or-later
// The enlarged picture shown over everything: one at a time.

class Lightbox {
  shown = $state<{ src: string; name: string } | null>(null);

  show(src: string, name: string): void {
    this.shown = { src, name };
  }

  close(): void {
    this.shown = null;
  }
}

export const lightbox = new Lightbox();
