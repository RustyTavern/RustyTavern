// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { highlightLive, renderBlock } from './markdown';
import { mediaLink, siteName } from './media';

const all = () => true;
const dom = (html: string) => html.replace(/ rel="[^"]*"/g, '');
/** The text a reader sees, read by the DOM. */
const strip = (html: string) => {
  const d = document.createElement('div');
  d.innerHTML = html;
  return d.textContent ?? '';
};

describe('mediaLink', () => {
  it('names the site the way the server does', () => {
    // The same table is in crates/rt-server/src/media.rs.
    for (const [raw, url, key] of [
      ['https://files.example/a.png#x', 'https://files.example/a.png', 'media.site.https.443.files.example'],
      ['http://Files.Example/a.png', 'https://files.example/a.png', 'media.site.https.443.files.example'],
      ['http://files.example:8080/a', 'http://files.example:8080/a', 'media.site.http.8080.files.example'],
      ['http://127.0.0.1:9/a', 'http://127.0.0.1:9/a', 'media.site.http.9.127.0.0.1'],
      ['http://localhost/a', 'http://localhost/a', 'media.site.http.80.localhost'],
    ])
      expect(mediaLink(raw!)).toMatchObject({ url, key });
    for (const bad of ['ftp://a.example/x', 'https://me:pw@a.example/x', 'http://[::1]/x', '/api/x', 'javascript:alert(1)'])
      expect(mediaLink(bad)).toBeNull();
  });

  it('shows a readable name in Settings', () => {
    expect(siteName('media.site.https.443.files.example')).toBe('files.example');
    expect(siteName('media.site.http.9.127.0.0.1')).toBe('http://127.0.0.1:9');
  });
});

describe('images and videos in messages', () => {
  const samples = {
    markdown: '![A tavern](https://files.example/a.png)',
    img: '<img src="https://files.example/a.png" alt="A tavern">',
    video: '<video src="https://files.example/a.mp4" controls></video>',
    source: '<video controls>\n<source src="https://files.example/a.webm" type="video/webm">\n</video>',
  };

  it('asks first, and loads nothing until the site is allowed', () => {
    for (const s of Object.values(samples)) {
      const html = renderBlock(s);
      expect(html).toContain('data-media-site="media.site.https.443.files.example"');
      expect(html).not.toMatch(/<(img|video)/);
    }
  });

  it('loads through this server, never from the site', () => {
    expect(renderBlock(samples.markdown, all)).toContain(
      '<img src="/api/media?url=https%3A%2F%2Ffiles.example%2Fa.png" alt="A tavern" loading="lazy">',
    );
    expect(renderBlock(samples.img, all)).toBe(renderBlock(samples.markdown, all));
    expect(renderBlock(samples.video, all)).toContain('<video src="/api/media?url=https%3A%2F%2Ffiles.example%2Fa.mp4" controls');
    expect(renderBlock(samples.source, all)).toContain('files.example%2Fa.webm" controls');
    expect(renderBlock('![clip](https://files.example/a.mp4)', all)).toContain('<video');
    for (const s of Object.values(samples)) expect(renderBlock(s, all)).not.toMatch(/ src="http/);
  });

  it('takes nothing else from a tag', () => {
    const html = renderBlock(
      `<img onerror="alert(1)" style="position:fixed" src='https://files.example/a.png?x=1&amp;y=2' width="300px" onload=alert(2)>`,
      all,
    );
    expect(html).toContain('width="300"');
    expect(html).toContain('x%3D1%26y%3D2');
    expect(html).not.toMatch(/onerror|onload|style|alert/);
    expect(renderBlock('<img src="https://files.example/a.png" alt="&quot;><script>x</script>">', all)).not.toContain('<script');
    expect(renderBlock('<img src="https://files.example/a.png" width="1&quot; onerror=x">', all)).not.toContain('width');
    expect(renderBlock('![a" onerror="x](https://files.example/a.png)', all)).toContain('alt="a&quot; onerror=&quot;x"');
  });

  it('keeps every other tag and address as text', () => {
    for (const s of [
      '<script src="https://files.example/a.js"></script>',
      '<iframe src="https://files.example/"></iframe>',
      '<img src="javascript:alert(1)">',
      '<img src="/api/logout">',
      '<img src="data:image/svg+xml;base64,AAAA">',
      '<imgx src="https://files.example/a.png">',
      '<video src="https://files.example/a.mp4">',
      '`<img src="https://files.example/a.png">`',
    ]) {
      expect(renderBlock(s, all)).toContain('&lt;');
      expect(renderBlock(s, all)).not.toMatch(/<(img|video|script|iframe)/);
    }
    expect(renderBlock('![x](/api/logout)', all)).not.toContain('<img');
  });

  it('shows a picture written into the message at once', () => {
    expect(renderBlock('![dot](data:image/png;base64,iVBORw0KGgo=)')).toContain('<img src="data:image/png;base64,iVBORw0KGgo="');
  });

  it('does not put a link in a link', () => {
    const s = `[${samples.markdown}](https://there.example)`;
    expect(dom(renderBlock(s)).match(/<a /g)).toHaveLength(1);
    expect(dom(renderBlock(s, all)).match(/<a /g)).toHaveLength(1);
  });

  it('keeps every character while typing', () => {
    for (const s of [...Object.values(samples), '![a *b*](https://x.example/a_(1).png "t") and *more*', `"see ${samples.img}" *yes*`])
      expect(strip(highlightLive(s))).toBe(s);
    expect(highlightLive(`${samples.img} *yes*`)).toContain('<em>');
  });

  it('stays fast on text full of open tags', () => {
    const start = performance.now();
    renderBlock('<img a="'.repeat(20_000));
    renderBlock('<video >'.repeat(20_000));
    expect(performance.now() - start).toBeLessThan(5000);
  });
});
