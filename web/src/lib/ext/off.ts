// SPDX-License-Identifier: AGPL-3.0-or-later
// The way out when a full access extension breaks the page: opening the app
// with `?extensions=off` loads this page without any (docs/extensions.md).

export const extensionsOff = typeof location !== 'undefined' && new URLSearchParams(location.search).get('extensions') === 'off';
