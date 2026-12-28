// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { parse, serialize } from './html';
import { cleanHtml, looksLikeMarkdown } from './paste';
import docs from './fixtures/google-docs.html?raw';
import notion from './fixtures/notion.html?raw';
import sheets from './fixtures/sheets.html?raw';
import web from './fixtures/web.html?raw';
import online from './fixtures/word-online.html?raw';
import word from './fixtures/word.html?raw';
import rtf from './fixtures/word.rtf?raw';

const paste = (html: string, extra?: string) => {
  const cleaned = cleanHtml(html, extra);
  return { saved: serialize(parse(cleaned.html)), ...cleaned };
};

describe('pasting from', () => {
  it('Word', () => {
    const { saved, images, html } = paste(word, rtf);
    expect(saved).toBe(
      '<h2>Field notes</h2><h2>Getting there</h2>' +
        '<p>Take the <strong>early</strong> train, <em>not</em> the <u>late</u> one, and see <a href="https://example.com/map">the map</a>. Bring <mark>water</mark>.</p>' +
        '<ul><li>Boots<ul><li>Spare laces</li></ul></li><li>Map</li></ul><p>Then:</p>' +
        '<ol start="3"><li>Walk</li><li>Rest</li></ol>' +
        '<table><tbody><tr><td><strong>Day</strong></td><td><strong>Distance</strong></td></tr><tr><td>One</td><td>12 km</td></tr></tbody></table>',
    );
    expect(images).toHaveLength(1);
    expect(images[0]).toMatchObject({ type: 'image/png', alt: 'A hut by a lake' });
    expect(atob(images[0].base64).slice(1, 4)).toBe('PNG');
    expect(html).toContain('data-upload="0"');
  });

  it('Word for the web', () => {
    expect(paste(online).saved).toBe('<h2>Packing</h2><ul><li><strong>Tent</strong><ul><li>Pegs</li></ul></li><li>Stove</li></ul>');
  });

  it('Google Docs', () => {
    const { saved, images, html } = paste(docs);
    expect(saved).toBe(
      '<h2>Launch plan</h2><h2>Who does what</h2>' +
        '<p>Write it <strong><em>well</em></strong>, read <a href="https://example.com/guide?a=1&amp;b=2">the guide</a> and mark <mark>this</mark>. E=mc<sup>2</sup></p>' +
        '<ul><li>Design<ul><li>Colors</li></ul></li><li>Build</li></ul>' +
        '<ul><li data-checked="true"><s>Book room</s></li></ul>' +
        '<table><tbody><tr><td><strong>Name</strong></td><td>Maya</td></tr></tbody></table>',
    );
    expect(images).toEqual([]);
    // Google's picture cannot be fetched from here. Its place is kept, to ask for the file.
    expect(html).toContain('<img src="https://lh7-rt.googleusercontent.com/');
  });

  it('Notion', () => {
    expect(paste(notion).saved).toBe(
      '<h2>Weekly review</h2><p>Things that <strong>went well</strong> and <code>did not</code>.</p>' +
        '<ul><li data-checked="false">Call the printer</li><li data-checked="true">Send invoice</li></ul>' +
        '<ol><li>First<ul><li>Nested</li></ul></li><li>Second</li></ol>' +
        '<aside data-tone="note"><p>Remember to breathe</p></aside>' +
        '<pre><code class="language-javascript">const a = 1 &lt; 2;\n  run(a);</code></pre><hr>' +
        '<table><thead><tr><th>Task</th><th>Owner</th></tr></thead><tbody><tr><td>Copy</td><td>Ana</td></tr></tbody></table>',
    );
  });

  it('a web page', () => {
    const { saved, html, images } = paste(web);
    expect(saved).toBe(
      '<h2>Slow bread</h2><h2>Why slow</h2><p>Good bread takes <strong>time</strong>.<br>And <em>salt</em>.</p><h3>Tools</h3>' +
        '<ul><li data-checked="true">Scale</li><li data-checked="false">Oven</li></ul>' +
        '<p>Day two</p><pre><code class="language-bash">mix --slow flour\nbake</code></pre>' +
        '<figure data-embed="https://www.youtube.com/embed/dQw4w9WgXcQ?si=abc"></figure>' +
        '<p>One cell of layout</p><p><strong>Crumb</strong></p><p>The inside</p><p>Press <code>Enter</code> now.</p>',
    );
    expect(images).toEqual([]);
    expect(html).toContain('src="https://cdn.example.com/loaf.jpg"');
    expect(html).not.toMatch(/stats\.example|steal|track|style=/);
  });

  it('a spreadsheet', () => {
    expect(paste(sheets).saved).toBe(
      '<table><tbody><tr><td><strong>Item</strong></td><td><strong>Price</strong></td></tr><tr><td>Tea</td><td>2.50</td></tr></tbody></table>',
    );
  });

  it('anywhere, a picture alone in its line as a figure', () => {
    const src = `/media/${'ab'.repeat(32)}.jpg`;
    const img = `<img src="${src}" alt="">`;
    expect(paste(`<p>a</p><div><p><span>${img}</span> </p></div><p>b</p>`).saved).toBe(`<p>a</p><figure>${img}</figure><p>b</p>`);
    expect(paste(`<p><a href="/x">${img}</a></p>`).saved).toBe(`<figure><a href="/x">${img}</a></figure>`);
    expect(paste(`<p>one ${img} two</p>`).saved).toBe(`<p>one ${img} two</p>`);
    // A link around several lines holds for each of them.
    expect(paste(`<a href="/x">a<p>${img}</p></a>`).saved).toBe(`<p><a href="/x">a</a></p><figure><a href="/x">${img}</a></figure>`);
    expect(paste(`<ul><li>${img}</li></ul>`).saved).toBe(`<ul><li><figure>${img}</figure></li></ul>`);
    // No empty line is left where the picture was.
    expect(parse(paste('<p>a</p><p><img src="https://x.test/a.png"></p>').html).childCount).toBe(2);
  });

  it('this site, as files that are already in the library', () => {
    const src = `/media/${'ab'.repeat(32)}.jpg`;
    const from = (origin: string) => paste(`<p>a</p><img src="${origin}${src}" alt="b" class="x">`).saved;
    expect(from(location.origin)).toBe(`<p>a</p><figure><img src="${src}" alt="b"></figure>`);
    expect(from('https://elsewhere.test')).toBe('<p>a</p>');
  });

  it('this site, with films and files', () => {
    const at = (ext: string, origin = '') => `${origin}/media/${'ab'.repeat(32)}.${ext}`;
    const copied = (origin: string) =>
      `<div style="color:red"><figure><video src="${at('mp4', origin)}" controls width="640" height="360"></video><figcaption>Us</figcaption></figure>` +
      `<p>a<video><source src="${at('webm', origin)}"></video></p>` +
      `<figure class="gesso-file"><a href="${at('pdf', origin)}"><span>Price list</span> <small>PDF</small></a></figure></div>`;
    expect(paste(copied(location.origin)).saved).toBe(
      `<figure><video src="${at('mp4')}" width="640" height="360"></video><figcaption>Us</figcaption></figure>` +
        `<p>a</p><figure><video src="${at('webm')}"></video></figure><figure><a href="${at('pdf')}">Price list</a></figure>`,
    );
    // From another site they hold a place that says so, and only what can be shown is saved.
    const other = paste(copied('https://elsewhere.test'));
    expect(parse(other.html).firstChild).toMatchObject({ type: { name: 'file' }, attrs: { src: at('mp4', 'https://elsewhere.test') } });
    expect(other.saved).toMatch(/^<p>Us<\/p><p>a<\/p><p><a href="https:\/\/elsewhere.test/);
  });
});

it('keeps what the editor itself copied', () => {
  const own = '<p data-pm-slice="1 1 []">a  b</p>';
  expect(cleanHtml(own)).toEqual({ html: own, images: [] });
});

it('knows Markdown from other text', () => {
  for (const text of ['# Title\n\ntext', '- a\n- b', '1. a\n2. b', 'some **bold** words', 'see [this](https://a.test)', '```js\nx\n```', '- [ ] todo', '| a | b |\n|---|---|\n| 1 | 2 |', '> quote']) {
    expect(looksLikeMarkdown(text), text).toBe(true);
  }
  for (const text of ['Hello there', '- one dash only', '2 * 3 * 4 = 24', '#hashtag', 'a_b_c and __init__', 'C:\\x [1] (see)', '1. Not a list\nbut a sentence']) {
    expect(looksLikeMarkdown(text), text).toBe(false);
  }
});

it('makes something safe and stable of any clipboard', () => {
  const parts = [
    ...word.split(/(?=<)/), ...online.split(/(?=<)/), ...docs.split(/(?=<)/), ...web.split(/(?=<)/), ...notion.split(/(?=<)/),
    '<script>x()</script>', '<img src=x onerror=x()>', '<a href="javascript:x()">', '<svg><style><img src=x onerror=x()>', '<math><mtext><table><mglyph>',
    '<img src="data:image/png;base64,iVBORw0KGgo=">', '<img src="data:text/html;base64,PHNjcmlwdD4=">', '<table>', '</table>', '<li data-aria-level="3">', '<ul><ul>',
  ].filter((part) => part.length < 2000);
  let seed = 11;
  const roll = (n: number) => {
    seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
    return (seed >> 8) % n;
  };
  for (let round = 0; round < 1500; round++) {
    const given = Array.from({ length: 1 + roll(30) }, () => parts[roll(parts.length)]).join('');
    const { saved, html } = paste(given, roll(2) ? rtf : '');
    expect(html, given).not.toMatch(/<script|\son\w+\s*=|javascript:/i);
    expect(serialize(parse(saved)), given).toBe(saved);
  }
}, 60_000);
