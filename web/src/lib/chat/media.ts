// SPDX-License-Identifier: AGPL-3.0-or-later
// Images and videos that messages link to (#723, #724): reading them out
// of the text, and the setting that allows a site. No DOM and no state, so
// the rules can be tested alone.

/** The user setting that allows a site: this, then `<scheme>.<port>.<host>`.
 *  `crates/rt-server/src/media.rs` builds the same key. */
export const SITE_PREFIX = 'media.site.';

export type MediaKind = 'img' | 'video';

export interface MediaLink {
  url: string;
  key: string;
  /** What the user is asked about: the host, with a port that is not the usual one. */
  site: string;
}

/**
 * An address the server can fetch for a message, or null for anything
 * else. `http` on the open internet becomes `https`, as browsers do for
 * images on secure pages.
 */
export function mediaLink(raw: string): MediaLink | null {
  if (!/^https?:\/\//i.test(raw)) return null;
  let u: URL;
  try {
    u = new URL(raw);
    const named = u.hostname.includes('.') && !/^[\d.]+$/.test(u.hostname);
    if (u.protocol === 'http:' && !u.port && named) u = new URL(raw.replace(/^http/i, 'https'));
  } catch {
    return null;
  }
  if (u.username || u.password) return null;
  u.hash = '';
  const port = u.port || (u.protocol === 'https:' ? '443' : '80');
  const key = `${SITE_PREFIX}${u.protocol.slice(0, -1)}.${port}.${u.hostname}`;
  return key.length <= 200 && /^[a-z0-9_.-]+$/.test(key) ? { url: u.href, key, site: u.host } : null;
}

/** The site a setting key allows, for the list in Settings. */
export function siteName(key: string): string {
  const [scheme, port, ...host] = key.slice(SITE_PREFIX.length).split('.');
  if (scheme === 'https' && port === '443') return host.join('.');
  return `${scheme}://${host.join('.')}${scheme === 'http' && port === '80' ? '' : `:${port}`}`;
}

/** A picture written into the message itself. Never SVG, which is a document. */
export function inlinePicture(src: string): boolean {
  return /^data:image\/(?:png|jpeg|gif|webp|avif);base64,[a-z0-9+/=]+$/i.test(src);
}

/** What a Markdown image shows, by its file name: people link videos that way too. */
export function mediaKind(src: string): MediaKind {
  return /\.(?:mp4|m4v|webm|mov|ogv)(?:[?#]|$)/i.test(src) ? 'video' : 'img';
}

export interface MediaTag {
  kind: MediaKind;
  /** The whole tag as written. */
  raw: string;
  src: string;
  alt: string;
  width: string;
}

/** Longest tag looked at, so text full of open tags stays cheap to read. */
const MAX_TAG = 4096;
const ATTRS = `(?:[^<>"']|"[^"]*"|'[^']*')*`;
const IMG = new RegExp(`^<img(?=[\\s/])(${ATTRS})>`, 'i');
const VIDEO = new RegExp(`^<video(?=[\\s>])(${ATTRS})>([^]*?)</video\\s*>`, 'i');
const SOURCE = new RegExp(`<source(?=\\s)(${ATTRS})>`, 'i');

/**
 * Reads an `<img>` or `<video>` at the start of `s`. Only the address, the
 * description and the width are taken; everything else on the tag, event
 * handlers and styles included, is dropped.
 */
export function parseTag(s: string, unescape: (s: string) => string): MediaTag | null {
  const near = s.slice(0, MAX_TAG);
  const m = IMG.exec(near) ?? VIDEO.exec(near);
  if (!m) return null;
  const kind = m[2] === undefined ? 'img' : 'video';
  const attrs = readAttrs(m[1]!, unescape);
  const source = m[2] ? SOURCE.exec(m[2]) : null;
  const src = attrs.src || (source ? (readAttrs(source[1]!, unescape).src ?? '') : '');
  if (!mediaLink(src) && !(kind === 'img' && inlinePicture(src))) return null;
  const width = /^(\d{1,4})(px|%)?$/.exec(attrs.width?.trim() ?? '');
  return {
    kind,
    raw: m[0],
    src,
    alt: attrs.alt || attrs.title || '',
    width: width ? width[1]! + (width[2] === '%' ? '%' : '') : '',
  };
}

function readAttrs(s: string, unescape: (s: string) => string): Partial<Record<string, string>> {
  const out: Partial<Record<string, string>> = {};
  for (const m of s.matchAll(/([a-z][a-z-]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'<>]+))/gi)) {
    // Like a browser, the first of two attributes with one name counts.
    out[m[1]!.toLowerCase()] ??= unescape(m[2] ?? m[3] ?? m[4] ?? '').trim();
  }
  return out;
}
