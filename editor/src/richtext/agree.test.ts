// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import cases from '../../../crates/gesso-render/tests/richtext_cases.json';
import { dropped, elements, embedUrl, linkOf, mediaId, renamed } from './allow';
import { parse, serialize } from './html';
import { schema } from './schema';

const again = (html: string) => serialize(parse(html));

/** Every element and attribute in `html`, as a browser reads it. */
function used(html: string): Set<string> {
  const out = new Set<string>();
  for (const el of new DOMParser().parseFromString(html, 'text/html').body.querySelectorAll('*')) {
    const tag = el.localName;
    out.add(tag);
    for (const { name } of el.attributes) out.add(`${tag} ${name}`);
  }
  return out;
}

const allowed = new Set(
  Object.entries(elements).flatMap(([tag, attrs]) => [tag, ...attrs.map(([name]) => `${tag} ${name}`)]),
);

describe('the editor and the server agree', () => {
  it.each(cases.canonical)('writes saved text back unchanged: %.60s', (html) => {
    expect(again(html)).toBe(html);
  });

  it.each(cases.clean.map(([name, , kept]) => [name, kept]))('reads what the server keeps: %s', (_, kept) => {
    // The server's result is what a browser reads: nothing moves or disappears.
    expect(new DOMParser().parseFromString(kept, 'text/html').body.innerHTML.replace(/ alt=""/g, '')).toBe(
      kept.replace(/&#39;/g, "'").replace(/ alt=""/g, ''),
    );
    const once = again(kept);
    expect(again(once)).toBe(once);
    for (const name of used(once)) expect(allowed).toContain(name);
    const words = (s: string) => new DOMParser().parseFromString(s, 'text/html').body.textContent?.replace(/\s+/g, '');
    expect(words(once)).toBe(words(kept));
  });

  it.each(cases.clean.map(([name, given]) => [name, given]))('is safe with what was given: %s', (_, given) => {
    const once = again(given);
    expect(again(once)).toBe(once);
    for (const name of used(once)) expect(allowed).toContain(name);
    expect(once).not.toMatch(/javascript:|onerror|onclick|<script/i);
  });

  it('has a place for everything on the list', () => {
    const rules = [...Object.values(schema.nodes), ...Object.values(schema.marks)].flatMap((t) =>
      (t.spec.parseDOM ?? []).map((r) => (r as { tag?: string }).tag?.replace(/\[.*/, '')),
    );
    const structure = ['figcaption', 'thead', 'tbody'];
    for (const tag of [...Object.keys(elements), ...Object.keys(renamed)]) {
      if (!structure.includes(tag) && tag !== 'tfoot') expect(rules, tag).toContain(tag);
    }
    for (const tag of dropped) expect(rules).not.toContain(tag);
  });

  it('has no tables in tables and no rows without cells', () => {
    expect(again('<table><tr><td><ul><li>a<table><tr><td>b</td><td>c</td></tr></table></li></ul></td><td>d</td></tr></table>')).toBe(
      '<table><tbody><tr><td><ul><li><p>a</p><p>b</p><p>c</p></li></ul></td><td>d</td></tr></tbody></table>',
    );
    expect(again('<table><tr><td rowspan="2">a</td><td rowspan="2">b</td></tr><tr></tr><tr><td>c</td><td>d</td></tr></table>')).toBe(
      '<table><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></tbody></table>',
    );
  });

  it('accepts the same addresses', () => {
    for (const [url, ok] of cases.links) expect([url, linkOf(url) !== null]).toEqual([url, ok]);
    for (const [url, ok] of cases.media) expect([url, mediaId(url) !== null]).toEqual([url, ok]);
    for (const [url, provider] of cases.embeds) expect([url, embedUrl(url) !== null]).toEqual([url, provider !== null]);
  });
});

describe('any text at all', () => {
  const parts = [
    'a', ' ', '\n', '&nbsp;', '&amp;', '<', 'x < y',
    `<img src="${cases.media[0][0]}">`, '<img src="https://x.test/a.png">', '<br>', '<hr>',
    '<figure data-embed="https://youtu.be/dQw4w9WgXcQ">', '<li data-checked="true">', '<td colspan="2">', '<td rowspan="3">',
    '<a href="/x">', `<a href="/media/${'ab'.repeat(32)}.pdf">`, `<video src="/media/${'ab'.repeat(32)}.mp4">`, `<source src="/media/${'ab'.repeat(32)}.mp3">`, '<a href="javascript:x">', '<pre><code class="language-js">', '<div>',
    '<ul data-gallery="3">', '<aside data-tone="tip">', '<p data-button="filled">', '</div>',
    ...Object.keys(elements).flatMap((tag) => [`<${tag}>`, `</${tag}>`]),
  ];
  // Repeatable, so a failure can be run again.
  let seed = 7;
  const roll = (n: number) => {
    seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
    return (seed >> 8) % n;
  };

  it('settles after one pass', () => {
    for (let round = 0; round < 3000; round++) {
      const html = Array.from({ length: 1 + roll(25) }, () => parts[roll(parts.length)]).join('');
      const once = again(html);
      expect(again(once), html).toBe(once);
      for (const name of used(once)) expect(allowed, html).toContain(name);
    }
    // A fixed amount of work, which a busy machine needs longer for than the usual five seconds.
  }, 60_000);
});
