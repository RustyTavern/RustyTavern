// SPDX-License-Identifier: AGPL-3.0-or-later
// Words and actions shared by every screen. A button that does the same thing
// in two places uses the same key here.

export const common = {
  action: {
    cancel: 'Cancel',
    close: 'Close',
    collapse: 'Close full screen',
    confirm: 'Confirm',
    delete: 'Delete',
    dismiss: 'Dismiss',
    edit: 'Edit',
    expand: 'Open {name} full screen',
    retry: 'Try again',
    save: 'Save',
    undo: 'Undo',
  },
  avatar: {
    enlarge: 'Enlarge picture',
    openCard: 'Open the character card of {name}',
  },
  state: {
    loading: 'Loading…',
    saving: 'Saving…',
  },
  size: {
    b: '{n} B',
    kb: '{n} KB',
    mb: '{n} MB',
    gb: '{n} GB',
  },
  error: {
    network: 'Could not reach the RustyTavern server. Check the connection and try again.',
    notSent: 'Could not reach the RustyTavern server, so this did not go through. Check the connection and try again.',
    notSaved: 'Could not reach the RustyTavern server, so your change was not saved. Check the connection and make the change again.',
    notConfirmed: 'The server had a problem, so your change may not be saved. Make the change again.',
  },
} as const;
