// SPDX-License-Identifier: AGPL-3.0-or-later
import { mount } from 'svelte';
import App from './App.svelte';
import './app.css';
import { initLocale } from './lib/i18n/index.svelte';
import { watchCredentials } from './lib/ui/credentials';

const font = Number(localStorage.getItem('rt.chat_font_size'));
if (font) document.documentElement.style.setProperty('--chat-font-size', `${font}px`);

// Labels rerender when the locale lands, so mounting does not wait for it.
void initLocale(location.search);

const target = document.getElementById('app')!;
watchCredentials(document.body);
const app = mount(App, { target });
document.getElementById('boot')?.remove();

// The service worker only caches the app's own files, never /api.
if ('serviceWorker' in navigator && import.meta.env.PROD) {
  addEventListener('load', () => void navigator.serviceWorker.register('/sw.js').catch(() => undefined));
}

export default app;
