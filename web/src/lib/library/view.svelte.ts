// SPDX-License-Identifier: AGPL-3.0-or-later
// How this device shows characters: a dense grid or a gallery of larger
// pictures (LIB-16). Shared by the library and the creator pages.

export type LibraryView = 'grid' | 'gallery';

const KEY = 'rt.library.view';

class View {
  current = $state<LibraryView>(globalThis.localStorage?.getItem(KEY) === 'gallery' ? 'gallery' : 'grid');

  toggle(): void {
    this.current = this.current === 'grid' ? 'gallery' : 'grid';
    localStorage.setItem(KEY, this.current);
  }
}

export const libraryView = new View();
