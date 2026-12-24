// SPDX-License-Identifier: AGPL-3.0-or-later
// The desktop window's page that asks which server to use (docs/desktop.md).
// The program behind it is not a RustyTavern server, so nothing of the app
// itself loads here.
import { mount } from 'svelte';
import '../app.css';
import { initLocale } from '../lib/i18n/index.svelte';
import Connect from './Connect.svelte';

// The saved theme belongs to a server; before one is chosen, the system's.
if (matchMedia('(prefers-color-scheme: light)').matches) document.documentElement.dataset.theme = 'light';
void initLocale(location.search);

export default mount(Connect, { target: document.getElementById('app')! });
