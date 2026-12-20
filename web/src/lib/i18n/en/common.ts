// SPDX-License-Identifier: AGPL-3.0-or-later
// Words and actions shared by every screen. A button that does the same thing
// in two places uses the same key here.

export const common = {
  error: {
    network: 'Could not reach the RustyTavern server. Check the connection; your change is kept and will be sent again.',
  },
} as const;
