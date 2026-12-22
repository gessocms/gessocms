// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import shapes from '../../../crates/gesso-render/tests/canvas_cases.json';
import cases from '../../../crates/gesso-render/tests/richtext_cases.json';
import { embedOf } from './embed';
import { published } from './frame';
import { BLOCKS, richNodes, RULES, type RichKit } from './rich';
import { publishedUrl } from './url';

const kit: RichKit = { rules: RULES, blocks: BLOCKS, publishedUrl, embedOf };

/** HTML with attributes in one order, so only what it says is compared. */
function plain(html: string | Node): string {
  const box = document.createElement('template');
  if (typeof html === 'string') box.innerHTML = html;
  else box.content.append(html);
  for (const el of box.content.querySelectorAll('*')) {
    const attrs = [...el.attributes].map((a) => [a.name, a.value] as const).sort();
    for (const [name] of attrs) el.removeAttribute(name);
    for (const [name, value] of attrs) el.setAttribute(name, value);
  }
  return box.innerHTML;
}

describe('rich text on the canvas', () => {
  it.each(shapes.published)('has the published form: %s', (_, html, out) => {
    const nodes = richNodes(html, kit, ({ provider }) => {
      const box = document.createElement('div');
      box.className = 'gesso-embed';
      box.dataset.provider = provider;
      return box;
    });
    expect(plain(nodes)).toBe(plain(out));
  });

  it.each(cases.canonical)('keeps saved text as it is: %.60s', (html) => {
    expect(plain(richNodes(html, kit))).toBe(plain(html));
  });

  it('holds nothing that is not published', () => {
    const allowed = Object.entries(RULES.elements).flatMap(([tag, attrs]) => [tag, ...attrs!.map(([name]) => `${tag} ${name}`)]);
    for (const [name, html] of cases.clean) {
      const box = document.createElement('div');
      box.append(richNodes(html, kit));
      // What it writes, a browser reads again.
      box.innerHTML = box.innerHTML;
      for (const el of box.querySelectorAll('*')) {
        expect(allowed, name).toContain(el.localName);
        for (const attr of el.attributes) expect(allowed, name).toContain(`${el.localName} ${attr.name}`);
        const href = el.getAttribute('href');
        if (href !== null) expect(publishedUrl(href), name).toBe(href);
      }
    }
  });

  it('knows which text needs the rich text styles', () => {
    for (const html of ['a', '<b>a</b>', 'a<br>b', '<a href="/p>">x</a>', '1 < p', '<div>a</div>', '<strike>a</strike>']) {
      expect(BLOCKS.test(html), html).toBe(false);
    }
    for (const html of ['<p>a', 'x<UL>', '<h1 class=x>', '<img src=x>', '<pre>a</pre>']) expect(BLOCKS.test(html), html).toBe(true);
    expect(published('/* why */\na{b:c}\n  d{e:f}\n')).toBe('a{b:c}d{e:f}');
  });
});
