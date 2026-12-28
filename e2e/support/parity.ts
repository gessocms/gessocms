// Compares published pages with the editor canvas, element by element.
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Browser, Page } from 'playwright-core';
import { payload, pdf, send, wav, webm } from './samples.ts';

/** Starters that come with the app, a page that uses every block inside a themed site, and one with every ready-made section. */
export const SITES = ['blank', 'blog', 'chain', 'changelog', 'club', 'event', 'handbook', 'journal', 'local-business', 'north-studio', 'portfolio', 'product-launch', 'restaurant', 'every block', 'every section'] as const;
const WIDTHS = [390, 768, 1280];
/** Widths at which nothing may scroll sideways either. */
const EDGES = [320, 1440];
const WEBFONT = 'https://fonts.googleapis.com/css2?family=Parity';

/** What a visitor sees of one element: its place, colours and type. */
interface Drawn {
  tag: string;
  text: string;
  box: [x: number, y: number, width: number, height: number];
  look: Record<string, string>;
}

/** The parts of Playwright's Page and Frame this needs. */
interface Surface {
  evaluate<T, A>(fn: (arg: A) => T | Promise<T>, arg: A): Promise<T>;
}

/** Largest difference in position or size, in CSS pixels, that still counts as the same. */
const TOLERANCE_PX = 1;

/**
 * Every published element under `root`, in document order. Elements the canvas adds take no part
 * in layout (`display: contents`) or are marked, and are left out. So are the landmark of the
 * content and the link that skips to it: the canvas is no page of its own. What holds a number or
 * a name together in a text that runs from right to left belongs to the words around it.
 */
function drawn(surface: Surface, root: string): Promise<Drawn[]> {
  return surface.evaluate(async (selector) => {
    await document.fonts.ready;
    const images = [...document.images];
    for (const image of images) image.loading = 'eager';
    await Promise.all(images.map((image) => image.decode().catch(() => {})));
    // Two frames, so a resize or late image has been laid out and drawn.
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const look = [
      'color', 'backgroundColor', 'backgroundImage', 'fontFamily', 'fontSize', 'fontWeight', 'fontStyle',
      'lineHeight', 'letterSpacing', 'textAlign', 'textTransform', 'textDecorationLine', 'whiteSpace',
      'display', 'flexDirection', 'flexWrap', 'opacity', 'boxShadow', 'objectFit',
      'borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth',
      'borderTopColor', 'borderBottomColor', 'borderTopLeftRadius',
      'filter', 'backdropFilter', 'transform', 'position', 'zIndex', 'overflowX', 'backgroundSize', 'backgroundPositionX', 'mixBlendMode', 'textDecorationColor',
      'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft',
    ] as const;
    const out = [];
    // The canvas shows a card in place of what other websites play, and of the button that asks before it does.
    for (const el of document.querySelectorAll(selector + ' *')) {
      const style = getComputedStyle(el);
      if (style.display === 'contents' || el.matches('main#site-content, .site-skip, bdi') || el.closest('script, style, [data-card], iframe, source, .gesso-ask > details')) continue;
      const r = el.getBoundingClientRect();
      const own = [...el.childNodes].filter((n) => n.nodeType === 3 || n.nodeName === 'BDI').map((n) => n.textContent ?? '');
      // Published markup may be indented. Space between blocks is not text.
      const inline = el.closest('span[style*="contents"]') ? '' : own.join('').trim();
      out.push({
        tag: el.tagName.toLowerCase(),
        text: inline,
        box: [r.x + scrollX, r.y + scrollY, r.width, r.height] as [number, number, number, number],
        look: Object.fromEntries(look.map((key) => [key, style[key]])),
      });
    }
    return out;
  }, root);
}

/** One line per difference, worst first by document order. Empty when the two look the same. */
function differences(published: Drawn[], canvas: Drawn[]): string[] {
  const out: string[] = [];
  const name = (d: Drawn) => `<${d.tag}> ${JSON.stringify(d.text.slice(0, 40))}`;
  if (published.length !== canvas.length) {
    out.push(`published has ${published.length} elements, the canvas has ${canvas.length}`);
  }
  for (let i = 0; i < Math.min(published.length, canvas.length); i++) {
    const a = published[i];
    const b = canvas[i];
    if (a.tag !== b.tag || a.text !== b.text) {
      out.push(`element ${i}: published ${name(a)}, canvas ${name(b)}`);
      break;
    }
    ['x', 'y', 'width', 'height'].forEach((side, n) => {
      if (Math.abs(a.box[n] - b.box[n]) > TOLERANCE_PX) {
        out.push(`${name(a)} ${side}: published ${a.box[n]}, canvas ${b.box[n]}`);
      }
    });
    for (const key of Object.keys(a.look)) {
      if (a.look[key] !== b.look[key]) out.push(`${name(a)} ${key}: published ${a.look[key]}, canvas ${b.look[key]}`);
    }
  }
  return out;
}

type Json = Record<string, unknown>;
type Block = { id: string; kind: string; props: Json; style: Record<string, string>; binding?: Json; children: Block[] };

/** Addresses in the media library, and the id of a form. */
type Files = Record<'image' | 'film' | 'sound' | 'paper' | 'form', string>;

/** Rich text with each kind of block, saved the way the writing editor writes it. */
const article = ({ image, film, sound, paper }: Files) =>
  [
    '<h2>Heading two</h2><h3>Heading three</h3><h4>Heading four</h4>',
    '<p>Words with <mark>marker</mark>, <code>code</code>, H<sub>2</sub>O, x<sup>2</sup> and ',
    '<a href="https://example.com" rel="noopener" target="_blank">a link</a>.</p>',
    '<ul><li><p>One</p><ol start="3"><li><p>Three</p></li></ol></li></ul>',
    '<ul><li data-checked="true"><p>Done</p></li><li data-checked="false"><p>To do</p><p>with more to say</p></li></ul>',
    '<table><thead><tr><th>Size</th><th>Price</th></tr></thead><tbody><tr><td>Small</td><td>10</td></tr>',
    '<tr><td colspan="2">Ask for more</td></tr></tbody></table>',
    '<pre><code class="language-js">const averyveryverylongname = "a line that is wider than a phone, and scrolls by itself";</code></pre>',
    '<blockquote><p>Quoted</p></blockquote><hr>',
    ...['small', 'medium', 'full'].map((size) => `<figure data-size="${size}"><img src="${image}" alt="A photo"><figcaption>As ${size}</figcaption></figure>`),
    `<p>In a line <img src="${image}" alt="" width="120"></p>`,
    '<figure data-embed="https://www.youtube.com/watch?v=dQw4w9WgXcQ"><figcaption>A film</figcaption></figure>',
    `<figure><video src="${film}" aria-label="Tour" width="320" height="180"></video><figcaption>The tour</figcaption></figure>`,
    `<figure data-size="full"><video src="${film}" width="320" height="180"></video></figure>`,
    `<figure><audio src="${sound}" aria-label="Bell"></audio></figure>`,
    `<figure><a href="${paper}">A price list with a name that is longer than a phone is wide</a><figcaption>For 2026</figcaption></figure>`,
  ].join('');

/** A shared part, and what one page says instead of its words. */
interface Shared {
  id: string;
  own: Record<string, Json>;
  /** A part with this one in it, in its other look, and what a page says inside both. */
  around: { id: string; own: Record<string, Json> };
}

/** The section that becomes the shared part. */
const PART = {
  id: 'part-box', kind: 'section', props: { padding: 16 }, style: { 'background-color': 'var(--site-accent)', color: '#ffffff', 'border-radius': 'var(--site-radius-l)' }, children: [
    { id: 'part-title', kind: 'heading', props: { level: 2, text: 'Call us', look: 'heading' }, style: {}, children: [] },
    { id: 'part-go', kind: 'button', props: { label: 'Call', href: '/contact', look: 'second' }, style: { 'hover:opacity': '0.8' }, children: [] },
  ],
};

/** A page that uses every block and most ways of styling one. */
function everything(files: Files, shared?: Shared): Block {
  const { image, film, form, sound } = files;
  let n = 0;
  const block = (kind: string, props: Json, style: Record<string, string> = {}, children: Block[] = [], binding?: Json): Block => ({
    id: String(++n).padStart(26, '0'),
    kind,
    props,
    style,
    ...(binding ? { binding } : {}),
    children,
  });
  const posts = (field?: string, more: Json = {}) => ({ collection: 'posts', ...(field ? { field } : {}), ...more });
  const inBlocks = () => [
    block('columns', { repeats: 'day' }, { display: 'grid', 'grid-template-columns': 'repeat(2, minmax(0, 1fr))', 'mobile:grid-template-columns': 'minmax(0, 1fr)', gap: '24px' }, [
      block('container', {}, {}, [block('icon', { icon: 'clock' }, { 'font-size': '32px' }), block('text', { text: 'Every day, 9:00 to 18:00' })]),
      block('gallery', {}, { display: 'grid', 'grid-template-columns': 'repeat(3, minmax(0, 1fr))', gap: '8px' }, [1, 2, 3].map(() => block('image', { src: image, alt: 'A photo' }, { width: '100%', 'aspect-ratio': '1 / 1', 'object-fit': 'cover' }))),
    ]),
    block('button-group', {}, { display: 'flex', 'flex-wrap': 'wrap', gap: '12px' }, [block('button', { label: 'Call', href: '/x', look: 'main' }), block('button', { label: 'Write', href: '/x', look: 'second' })]),
    block('divider', {}),
    block('divider', {}, { margin: '40px 0', 'border-top': '3px solid #cc8844' }),
    block('accordion', { text: 'Closed until somebody asks' }, {}, [block('text', { text: 'Here is the answer.' })]),
    block('accordion', { text: 'Open from the start', open: true, look: 'subheading' }, { 'border-color': '#cc8844' }, [block('text', { text: 'You see me at once.' }), block('button', { label: 'More', href: '/x' })]),
    block('video', { src: film, text: 'The tour' }, { 'max-width': '480px', 'border-radius': '12px' }),
    block('form', { form }, { 'max-width': '480px' }),
    block('social-links', {}, { display: 'flex', gap: '16px' }, ['instagram', 'facebook'].map((icon) => block('icon', { icon, href: `https://www.${icon}.com/gesso` }))),
    block('logo', {}, { 'font-weight': '700' }),
    block('logo', { src: image }, { height: '40px' }),
    block('menu', {}, { gap: '20px' }),
    block('menu', { stacked: true }),
    ...['points', 'numbers', 'ticks', 'none'].map((marks) => block('list', { marks, repeats: 'line' }, { display: 'flex', 'flex-direction': 'column', gap: '8px' }, [block('text', { text: 'A line' }, { margin: '0' }), block('heading', { level: 3, text: 'A heading in a line' }), block('text', { rich: true, text: 'With <b>bold</b> words' })])),
    block('quote', {}, { 'border-left': '3px solid #cc8844', 'padding-left': '16px' }, [block('text', { text: 'Every loaf was gone by nine.' }), block('text', { text: 'A neighbour' })]),
    block('quote', {}, {}, [block('heading', { level: 3, text: 'A heading as the words' }), block('text', { text: 'And' }), block('container', {}, {}, [block('text', { text: 'Two' }), block('text', { text: 'lines' })])]),
    block('table', { text: 'Prices', head: true, side: true, repeats: 'row' }, {}, [['What', 'Small', 'Large'], ['Loaf', '3.20', '5.40'], ['A cake with a name that is longer than the others', '18', '26']].map((row) => block('container', {}, {}, row.map((text) => block('text', { text }))))),
    block('table', {}, {}, [block('container', {}, {}, [block('image', { src: image, alt: 'A photo' }, { width: '80px' }), block('button', { label: 'Order', href: '/x' })])]),
    block('tabs', { repeats: 'tab' }, {}, ['Bread', 'Cake'].map((text) => block('accordion', { text }, {}, [block('text', { text: `About ${text}` })]))),
    block('code', { text: 'npm install\n  --save-dev a-package-with-a-name-that-is-wider-than-a-phone-and-scrolls' }),
    block('audio', { src: sound, text: 'The bell of the shop' }),
    block('embed', { href: 'https://vimeo.com/76979871', ask: true }, { 'background-color': '#222222' }),
    block('spacer', {}, { height: '40px' }),
    block('contents', { depth: 3 }),
    block('search', {}),
  ];
  const row = { display: 'flex', gap: '24px', 'tablet:flex-wrap': 'wrap', 'mobile:flex-wrap': 'nowrap', 'mobile:flex-direction': 'column' };
  return block('section', { padding: 24 }, { 'font-family': 'Georgia, serif', color: '#20304a', 'background-color': '#fdfaf3' }, [
    // Browser defaults: nothing here has a style of its own.
    ...[1, 2, 3, 4, 5, 6].map((level) => block('heading', { level, text: `Plain heading ${level}` })),
    block('text', { text: 'Plain text' }),
    block('link', { text: 'Plain link', href: '/about' }),
    block('link', { text: 'A link that goes nowhere' }),
    block('button', { label: 'Plain button' }),
    block('button', { label: 'Button with an address', href: '#top' }),
    block('image', { src: image, alt: 'Full size' }),
    block('text', {
      rich: true,
      text: 'Some <b>bold</b>, <i>italic</i> and <a href="https://example.com/x">linked</a> words.<br>Second line.',
    }),
    block('text', { rich: true, text: '<p>One</p><ul><li>Two</li><li>Three</li></ul><blockquote>Four</blockquote>' }),
    // Everything the writing editor can make.
    block('text', { rich: true, text: article(files) }, { 'max-width': '680px' }),
    // Styles that depend on the order of declarations and on the width.
    block('heading', { level: 2, text: 'Order of styles' }, {
      margin: '0', 'margin-top': '32px', padding: '4px 8px', 'padding-left': '40px', border: '1px solid #ccc', 'border-left': '6px solid #d63614',
      'font-size': '48px', 'tablet:font-size': '36px', 'mobile:font-size': '24px', 'mobile:padding': '2px',
    }),
    block('container', { gap: 12 }, row, [
      block('container', {}, { flex: '1', 'background-color': '#ffffff', padding: '16px', 'border-radius': '12px' }, [
        block('heading', { level: 3, text: 'Card' }, { margin: '0 0 8px' }),
        block('text', { text: 'averyveryverylongwordthatcannotbreakanywhereexceptwhereithastobreak' }),
        block('button', { label: 'Styled', href: '/x' }, { display: 'inline-block', padding: '12px 20px', 'background-color': '#5742cf', color: '#ffffff', 'text-decoration': 'none' }),
      ]),
      block('image', { src: image, alt: 'Narrow' }, { width: '240px', 'mobile:width': '100%', 'border-radius': '8px' }),
    ]),
    // The looks a site has names for, and measures from its design.
    ...['title', 'heading', 'subheading', 'lead', 'body', 'small'].map((look) => block('text', { text: `As ${look}`, look }, { margin: 'var(--site-space-s) 0' })),
    ...['main', 'second', 'quiet'].map((look) => block('button', { label: `As ${look}`, href: '/x', look }, { 'mobile:padding': 'var(--site-space-l)', 'hover:color': '#111111' })),
    ...(shared ? [block('part', { part: shared.id }), block('part', { part: shared.id, own: shared.own }), block('part', { part: shared.id, variant: 'light', own: shared.own }), block('part', { part: shared.around.id, own: shared.around.own })] : []),
    ...inBlocks(),
    block('embed', { href: 'https://www.youtube.com/watch?v=dQw4w9WgXcQ', text: 'A video' }, { 'max-width': '560px', margin: '24px 0' }),
    block('collection-list', {}, { ...row, 'flex-wrap': 'wrap' }, [
      block('container', {}, { flex: '1', 'min-width': '180px' }, [
        block('image', {}, { width: '100%' }, [], posts('cover')),
        block('heading', { level: 3, text: 'Sample' }, {}, [], posts('title')),
        block('text', {}, {}, [], posts('body')),
        block('link', { text: 'Read more' }, {}, [], posts(undefined, { href: 'url' })),
      ]),
    ], posts(undefined, { list: { limit: 2 } })),
    // Every setting of a list, with each way to write a date.
    block('collection-list', {}, {}, [
      block('container', {}, {}, [
        block('heading', { level: 3 }, {}, [], posts('$title')),
        ...['date:long', 'date:medium', 'date:iso'].map((format) => block('text', { format }, {}, [], posts('published', { props: { datetime: 'published' } }))),
        block('button', {}, {}, [], posts(undefined, { props: { label: '$title', href: 'url' } })),
      ]),
    ], posts(undefined, { list: { sort: [{ field: 'title', dir: 'desc' }], filter: [{ field: 'published', op: 'not_empty' }], per_page: 1 } })),
    block('collection-list', {}, {}, [block('text', {}, {}, [], posts('$title'))],
      posts(undefined, { list: { filter: [{ field: 'title', op: 'eq', value: 'Nobody' }], empty: 'Nothing to read yet' } })),
  ]);
}

/** The add-on that comes as an example, as one file. */
const EXAMPLE = (() => {
  const folder = join(import.meta.dirname, '..', '..', 'examples', 'addons', 'opening-hours');
  const read = (path: string) => readFileSync(join(folder, path), 'utf8');
  const addon = JSON.parse(read('addon.json'));
  for (const block of addon.blocks) Object.assign(block, { html: read(`blocks/${block.id}.html`), css: read(`blocks/${block.id}.css`) });
  return JSON.stringify(addon);
})();

/** Install it, and put its block below everything else, in both of its looks. */
async function addFromAddon(page: Page, site: string, home: string, src: string): Promise<void> {
  const { file } = await call<{ file: string }>(page, 'POST', `${site}/addon-file`, JSON.parse(EXAMPLE));
  await call(page, 'POST', `${site}/addons`, { file });
  const days = { list: [{ day: { text: 'Monday to Friday' }, hours: { text: '9:00 to 17:00' } }, { day: { text: 'Saturday' }, hours: { text: '' } }] };
  const more = { photo: { src, alt: 'The shop' }, note: { text: 'Closed in August.\nAsk us.' }, label: { text: 'Find us' }, more: { href: '/contact' } };
  const { root } = await call<{ root: Block }>(page, 'GET', `/api/editor/pages/${home}`);
  let n = 0;
  const block = (kind: string, props: Json, children: Block[] = []): Block => ({ id: String(900 + ++n).padStart(26, '0'), kind, props, style: {}, children });
  const both = [
    block('addon', { block: 'opening-hours/week', fields: { title: { text: 'Opening hours' }, days } }),
    block('addon', { block: 'opening-hours/week', fields: { days, ...more }, options: { look: 'card', lines: false } }),
  ];
  await call(page, 'POST', `${site}/pages/${home}/changes`, {
    keep: true,
    patch: [{ op: 'insert', parent: root.id, index: root.children.length, node: block('section', { padding: 24 }, both) }],
  });
}

/** What an item page can have besides its fields: text of its own, and the other items. */
function besides(files: Files): Block {
  const own = everything(files);
  const list = own.children.filter((n) => n.kind === 'collection-list')[0];
  return {
    ...own,
    children: [
      own.children.find((n) => String(n.props.text).startsWith('<h2>'))!,
      { ...list, binding: { collection: 'posts', list: { filter: [{ field: '$slug', op: 'ne', value: '$current' }], empty: 'No others' } } },
    ],
  };
}

/** Header, menu, footer, theme and web font around every page. */
const SITE_CHROME = {
  webfont_url: WEBFONT,
  webfont_family: 'Parity',
  components: [
    { name: 'Notice', placement: 'header', node: { id: 'chrome-notice', kind: 'container', props: {}, style: { padding: '8px 16px', 'background-color': '#20304a', color: '#ffffff' }, children: [
      { id: 'chrome-notice-text', kind: 'text', props: { text: 'Free delivery this week' }, style: { margin: '0', 'mobile:font-size': '13px' }, children: [] },
    ] } },
    { name: 'Colophon', placement: 'footer', node: { id: 'chrome-foot', kind: 'text', props: { text: 'Made in Lisbon' }, style: { 'text-align': 'center' }, children: [] } },
  ],
  links: [{ label: 'Home', href: '/', depth: 0 }, { label: 'About', href: '/about', depth: 0 }],
  theme: { font: 'serif', ink: '#20304a', paper: '#fdfaf3', accent: '#7a2e5d', spacing: 24 },
};

const POSTS = ['Alpha', 'Beta', 'Gamma'].map((title) => ({
  slug: title.toLowerCase(),
  status: title === 'Gamma' ? 'draft' : 'published',
  data: { title, body: `<p>About <b>${title}</b></p><ul><li data-checked="true"><p>Read</p></li></ul>`, published: '2026-12-01' },
}));

export async function freePort(): Promise<number> {
  const probe = createServer();
  await new Promise<void>((done) => probe.listen(0, '127.0.0.1', done));
  const { port } = probe.address() as { port: number };
  await new Promise((done) => probe.close(done));
  return port;
}

/** Call the API from the page, with the browser's own session. */
export async function call<T = Json>(page: Page, method: string, path: string, body?: unknown): Promise<T> {
  const res = await page.evaluate(
    async ([method, path, body]) => {
      const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
      const res = await fetch(path, { method, body, headers: { 'content-type': 'application/json', 'x-csrf-token': csrf } });
      return { ok: res.ok, text: await res.text() };
    },
    [method, path, body === undefined ? undefined : JSON.stringify(body)] as const,
  );
  if (!res.ok) throw new Error(`${method} ${path}: ${res.text.slice(0, 300)}`);
  return (res.text ? JSON.parse(res.text) : null) as T;
}

/** A photo large enough to get resized copies, uploaded to the media library. */
export function upload(page: Page): Promise<{ id: string; src: string }> {
  return page.evaluate(async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 900;
    canvas.height = 500;
    const draw = canvas.getContext('2d')!;
    draw.fillStyle = '#cc8844';
    draw.fillRect(0, 0, 900, 500);
    draw.fillStyle = '#224466';
    draw.fillRect(100, 100, 300, 300);
    const form = new FormData();
    form.append('file', await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!), 'image/png')), 'photo.png');
    const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
    return (await fetch('/api/editor/media', { method: 'POST', headers: { 'x-csrf-token': csrf }, body: form })).json();
  });
}

async function filesOf(page: Page, image: string): Promise<Files> {
  const { sites } = await call<{ sites: { id: string }[] }>(page, 'GET', '/api/editor/sites');
  const field = (label: string, kind: string, more: Json = {}) => ({ label, kind, required: true, ...more });
  const form = await call<{ id: string }>(page, 'POST', `/api/editor/sites/${sites[0].id}/forms`, {
    title: 'Order',
    fields: [field('Your name', 'text'), field('Mail', 'email'), field('Size', 'select', { options: ['Small', 'Large'] }), field('Wishes', 'textarea', { required: false })],
  });
  const put = async (name: string, type: string, data: string | Buffer) => (await send(page, payload(name, type, data))).src;
  return {
    form: form.id,
    image,
    film: await put('Tour.webm', 'video/webm', await webm(page)),
    sound: await put('Bell.wav', 'audio/wav', wav()),
    paper: await put('Prices.pdf', 'application/pdf', pdf('Prices')),
  };
}

/** First-run setup, then a site made from a starter. */
async function makeSite(page: Page, name: (typeof SITES)[number]): Promise<void> {
  const every = name === 'every block';
  const sections = name === 'every section';
  await call(page, 'POST', '/api/auth/setup', { name: 'Parity', email: 'owner@gesso.test', password: 'e2e-owner-password' });
  const home = await call<{ id: string }>(page, 'POST', '/api/editor/pages', { title: 'Home', slug: '', starter: every || sections ? 'journal' : name });
  const { sites } = await call<{ sites: { id: string }[] }>(page, 'GET', '/api/editor/sites');
  const site = `/api/editor/sites/${sites[0].id}`;
  if (name === 'local-business') {
    const { pages } = await call<{ pages: { id: string }[] }>(page, 'GET', '/api/editor/pages');
    for (const { id } of pages) await fillIn(page, site, id);
  }
  if (!every && !sections && name !== 'journal') return;
  const { collections } = await call<{ collections: { id: string; slug: string }[] }>(page, 'GET', `${site}/collections`);
  const posts = `/api/editor/collections/${collections.find((c) => c.slug === 'posts')!.id}`;
  const { fields } = await call<{ fields: { key: string }[] }>(page, 'GET', posts);
  if (!fields.some((f) => f.key === 'published')) await call(page, 'POST', `${posts}/fields`, { name: 'Published', key: 'published', type: 'date', required: false });
  const photo = every ? await upload(page) : null;
  if (photo) {
    await call(page, 'POST', `${posts}/fields`, { name: 'Cover', key: 'cover', type: 'image', required: false });
    await call(page, 'POST', `${posts}/fields`, { name: 'Address', key: 'url', type: 'text', required: false });
  }
  for (const post of POSTS) {
    // Only the first has a cover, so an item without an image is compared too.
    const more = photo ? { url: `/posts/${post.slug}`, ...(post.slug === 'alpha' ? { cover: photo.id } : {}) } : {};
    await call(page, 'POST', `${posts}/items`, { ...post, data: { ...post.data, ...more } });
  }
  if (sections) await addSections(page, site, home.id);
  if (!photo) return;
  const { root } = await call<{ root: Block }>(page, 'GET', `/api/editor/pages/${home.id}`);
  const part = await call<{ id: string; root: Block }>(page, 'POST', `${site}/parts`, { name: 'Call', node: PART });
  const [title, go] = part.root.children[0].children;
  // Another look with other colors, a smaller title and no button.
  await call(page, 'POST', `${site}/pages/${part.id}/changes`, {
    keep: true,
    patch: [
      { op: 'set', id: part.root.id, prop: 'variants', value: [{ id: 'light', name: 'Light' }] },
      { op: 'set', id: part.root.children[0].id, prop: 'shared', value: { looks: { light: { style: { 'background-color': '#f4efe4', color: '#20304a', 'border-radius': null, 'mobile:padding': '4px' } } } } },
      { op: 'set', id: title.id, prop: 'shared', value: { name: 'Headline', looks: { light: { look: 'subheading' } } } },
      { op: 'set', id: go.id, prop: 'shared', value: { hideable: true, looks: { light: { hidden: true } } } },
    ],
  });
  await call(page, 'POST', `/api/editor/pages/${part.id}/publish`, {});
  const outer = await call<{ id: string; root: Block }>(page, 'POST', `${site}/parts`, { name: 'Around', node: {
    id: 'around-box', kind: 'section', props: {}, style: { display: 'flex', gap: '12px' }, children: [
      { id: 'around-one', kind: 'part', props: { part: part.id, variant: 'light' }, style: {}, children: [] },
      { id: 'around-two', kind: 'part', props: { part: part.id }, style: {}, children: [] },
    ],
  } });
  await call(page, 'POST', `/api/editor/pages/${outer.id}/publish`, {});
  const [one, two] = outer.root.children[0].children;
  const shared = {
    id: part.id,
    own: { [title.id]: { text: 'Call this shop' }, [go.id]: { href: '/shop' } },
    around: { id: outer.id, own: { [`${one.id}.${title.id}`]: { text: 'Said from outside' }, [`${two.id}.${go.id}`]: { hidden: true } } },
  };
  await call(page, 'POST', `${site}/pages/${home.id}/changes`, {
    keep: true,
    patch: [
      ...root.children.map(({ id }) => ({ op: 'remove', id })),
      { op: 'insert', parent: root.id, index: 0, node: everything(await filesOf(page, photo.src), shared) },
    ],
  });
  await addFromAddon(page, site, home.id, photo.src);
  const look = await call(page, 'GET', `${site}/appearance`);
  await call(page, 'PUT', `${site}/appearance`, { ...look, ...SITE_CHROME });
  await addGuide(page, site);
}

/** Every ready-made section below each other, as they come out of the list. */
async function addSections(page: Page, site: string, home: string): Promise<void> {
  const { root } = await call<{ root: Block }>(page, 'GET', `/api/editor/pages/${home}`);
  await call(page, 'POST', `${site}/forms`, { title: 'Contact', fields: [{ label: 'Message', kind: 'textarea', required: true }] });
  const all = await call(page, 'GET', '/api/editor/sections');
  const { texts } = await call<{ texts: Record<string, Json> }>(page, 'GET', `${site}/sections`);
  await call(page, 'POST', `${site}/pages/${home}/changes`, {
    keep: true,
    patch: [
      ...root.children.map(({ id }) => ({ op: 'remove', id })),
      ...Object.keys(all).map((section, index) => ({ op: 'insert_section', parent: root.id, index, section, texts: texts[section] ?? {} })),
    ],
  });
  await fillIn(page, site, home);
}

/** Put a picture and a map where a page has none yet. The canvas shows such a place, and visitors do not see it. */
async function fillIn(page: Page, site: string, id: string): Promise<void> {
  const { root } = await call<{ root: Block }>(page, 'GET', `/api/editor/pages/${id}`);
  const { src } = await upload(page);
  const patch: Json[] = [];
  const look = (node: Block) => {
    if (node.kind === 'image' && !node.binding && !node.props.src) patch.push({ op: 'set', id: node.id, prop: 'src', value: src });
    if (node.kind === 'embed' && !node.props.href) patch.push({ op: 'set', id: node.id, prop: 'href', value: 'https://maps.google.com/maps?q=12+Garden+Street&output=embed' });
    node.children.forEach(look);
  };
  look(root);
  if (patch.length) await call(page, 'POST', `${site}/pages/${id}/changes`, { keep: true, patch });
}

/** What plugins write into pages, and two pages long enough for all of it. */
const PLUGINS = {
  'home-link': {},
  'reading-time': {},
  'table-of-contents': { open: true },
  'contact-form': { action: 'https://forms.example.com/in' },
};

async function addGuide(page: Page, site: string): Promise<void> {
  const node = (n: number, kind: string, props: Json, children: Block[] = [], style = {}): Block =>
    ({ id: String(900 + n).padStart(26, '0'), kind, props, style, children });
  const guide = node(0, 'section', {}, [
    ...['Finding us', 'By train', 'By car'].map((text, i) => node(i + 1, 'heading', { level: i ? 2 : 1, text })),
    node(4, 'text', { text: 'Two minutes from the station.' }),
    // The home page has no way to show.
    node(5, 'breadcrumbs', {}),
  ], { padding: '40px var(--site-gutter)' });
  // The first heading beside something else: what plugins write goes under both.
  const beside = node(10, 'section', {}, [
    node(11, 'container', {}, [node(12, 'heading', { level: 1, text: 'Opening hours' }), node(13, 'text', { text: 'Every day but Monday.' })], { flex: '1' }),
    node(14, 'text', { text: 'Call before you come.' }, [], { flex: '1' }),
  ], { display: 'flex', gap: '32px', padding: '40px var(--site-gutter)', 'mobile:flex-direction': 'column' });
  const hours = node(15, 'section', {}, [beside, node(16, 'heading', { level: 2, text: 'In summer' }), node(17, 'heading', { level: 2, text: 'In winter' })]);
  for (const [title, own] of [['Guide', guide], ['Hours', hours]] as const) {
    const { id } = await call<{ id: string }>(page, 'POST', '/api/editor/pages', { title, slug: title.toLowerCase() });
    const { root } = await call<{ root: Block }>(page, 'GET', `/api/editor/pages/${id}`);
    const patch = [...root.children.map((c) => ({ op: 'remove', id: c.id })), { op: 'insert', parent: root.id, index: 0, node: own }];
    await call(page, 'POST', `${site}/pages/${id}/changes`, { keep: true, patch });
  }
  for (const [plugin, config] of Object.entries(PLUGINS)) {
    await call(page, 'POST', `${site}/extensions/${plugin}/install`);
    await call(page, 'PUT', `${site}/extensions/${plugin}/config`, { config });
  }
}

/** A collection that no starter has laid out: "Notes" with Alpha and Beta, and no pages for them yet. */
async function addNotes(page: Page): Promise<void> {
  const { sites } = await call<{ sites: { id: string }[] }>(page, 'GET', '/api/editor/sites');
  const { id } = await call<{ id: string }>(page, 'POST', `/api/editor/sites/${sites[0].id}/collections`, { name: 'Notes', singular_name: 'Note' });
  const notes = `/api/editor/collections/${id}`;
  await call(page, 'POST', `${notes}/fields`, { name: 'Published', key: 'published', type: 'date', required: false });
  for (const { slug, status, data } of POSTS) {
    await call(page, 'POST', `${notes}/items`, { slug, status, data: { title: data.title, published: data.published } });
  }
}

export interface Site {
  base: string;
  /** Signed in as the owner. */
  editor: Page;
  /** Anyone else. */
  visitor: Page;
  pages: { id: string; slug: string }[];
  /** Where the server keeps its files. */
  dir: string;
}

/** Run `use` against a server of its own where nobody has an account yet. It is gone afterwards. */
export async function withServer<T>(bin: string, use: (base: string, dir: string) => Promise<T>, more: string[] = [], env: Record<string, string> = {}): Promise<T> {
  const dir = mkdtempSync(join(tmpdir(), 'gesso-parity-'));
  const port = await freePort();
  const base = `http://localhost:${port}`;
  const limits = ['--rate-limit-burst', '5000', '--rate-limit-refill', '1000'];
  // Nobody answers there: the server would ask the real font service for WEBFONT.
  const offline = ['--webfont-test-base-url', 'http://127.0.0.1:9'];
  const server = spawn(bin, ['--data-dir', dir, '--addr', `127.0.0.1:${port}`, '--origin', base, ...limits, ...offline, ...more], { stdio: 'ignore', env: { ...process.env, ...env } });
  try {
    for (let i = 0; ; i++) {
      if (await fetch(`${base}/healthz`).then((r) => r.ok, () => false)) break;
      if (i > 300) throw new Error('the server did not start');
      await new Promise((done) => setTimeout(done, 100));
    }
    return await use(base, dir);
  } finally {
    server.kill('SIGTERM');
    await new Promise((done) => (server.exitCode === null ? server.once('exit', done) : done(null)));
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Run `use` against a new site on a server of its own. */
export function withSite<T>(browser: Browser, bin: string, name: (typeof SITES)[number], use: (site: Site) => Promise<T>, more: string[] = []): Promise<T> {
  return withServer(bin, (base, dir) => onSite(browser, base, dir, name, use), more);
}

async function onSite<T>(browser: Browser, base: string, dir: string, name: (typeof SITES)[number], use: (site: Site) => Promise<T>): Promise<T> {
  const inside = await browser.newContext({ viewport: { width: 2000, height: 1000 } });
  // The published files are compared as any host would serve them. The canvas keeps its own policy.
  const outside = await browser.newContext({ bypassCSP: true });
  try {
    // Nothing leaves the machine. The web font answers with a font whose letters are all one width,
    // so a canvas that ignored it would measure differently.
    for (const each of [inside, outside]) {
      await each.route(
        (url) => url.hostname !== 'localhost',
        (route) =>
          route.request().url() === WEBFONT
            ? route.fulfill({ contentType: 'text/css', body: '@font-face{font-family:Parity;src:local("Courier New"),local("DejaVu Sans Mono"),local("Liberation Mono")}' })
            : route.abort(),
      );
    }
    const editor = await inside.newPage();
    const visitor = await outside.newPage();
    await editor.goto(`${base}/editor/`);
    await makeSite(editor, name);
    const { pages } = await call<Pick<Site, 'pages'>>(editor, 'GET', '/api/editor/pages');
    return await use({ base, editor, visitor, pages, dir });
  } finally {
    await inside.close();
    await outside.close();
  }
}

/** Publish pages and open one as a visitor. */
export async function publishAndVisit({ base, editor, visitor }: Site, page: Site['pages'][number]): Promise<void> {
  await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`);
  const path = page.slug ? `/${page.slug}/` : '/';
  const live = async () => (await visitor.goto(base + path))?.status() === 200 && new URL(visitor.url()).pathname === path;
  for (let i = 0; !(await live()); i++) {
    if (i > 50) throw new Error(`${path} was not published`);
    await visitor.waitForTimeout(100);
  }
}

/**
 * Publish every page of a site and compare it with the canvas at phone, tablet and desktop width.
 * Returns what differs, and any published page wider than its window.
 */
export function compareSite(browser: Browser, bin: string, name: (typeof SITES)[number]): Promise<Found> {
  return withSite(browser, bin, name, async (site) => {
    const { base, editor, visitor, pages } = site;
    const found: Found = { compared: 0, problems: [] };
    // Visitors get no samples and no links to drafts, so publish them all before the first one is compared.
    for (const page of pages) {
      const { drafts } = await call<{ drafts?: { id: string }[] }>(editor, 'GET', `/api/editor/pages/${page.id}/checks`);
      await call(editor, 'POST', `/api/editor/pages/${page.id}/publish`, { with: (drafts ?? []).map((draft) => draft.id) });
    }
    for (const page of pages) await publishAndVisit(site, page);
    for (const page of pages) {
      await visitor.goto(base + (page.slug ? `/${page.slug}/` : '/'));
      await editor.goto(`${base}/editor/?page=${page.id}#design`);
      await compareOpen(site, `/${page.slug}`, found);
    }
    return found;
  });
}

interface Found {
  compared: number;
  problems: string[];
}

/** Compare what a visitor and the editor have open. */
export async function compareOpen({ editor, visitor }: Pick<Site, 'editor' | 'visitor'>, path: string, found: Found): Promise<void> {
  const { problems } = found;
  const handle = await editor.waitForSelector('iframe[title="Page canvas"]');
  const canvas = await handle.contentFrame();
  if (!canvas) throw new Error('the canvas did not open');
  // The page is drawn once the theme, menu and items around it are known.
  await canvas.waitForSelector('#page [data-node-id]', { state: 'attached' });
  for (const width of WIDTHS) {
    const height = await handle.evaluate((frame: HTMLElement, width) => {
      document.documentElement.style.setProperty('--canvas-width', `${width}px`);
      return frame.clientHeight;
    }, width);
    await visitor.setViewportSize({ width, height });
    await canvas.waitForFunction((w) => innerWidth === w, width);
    const published = await drawn(visitor, 'body');
    const at = `${path} at ${width}px`;
    found.compared += published.length;
    if (!published.length) problems.push(`${at}: nothing was published`);
    problems.push(...differences(published, await drawn(canvas, '#page')).map((line) => `${at}: ${line}`));
    const wide = await visitor.evaluate(() => document.documentElement.scrollWidth);
    if (wide > width) problems.push(`${at}: the published page is ${wide}px wide`);
  }
  for (const width of EDGES) {
    await visitor.setViewportSize({ width, height: 900 });
    const wide = await visitor.evaluate(() => document.documentElement.scrollWidth);
    if (wide > width) problems.push(`${path} at ${width}px: the published page is ${wide}px wide`);
  }
}

/** Names, block styles and a dark mode that a site gave itself. */
const DESIGN = {
  dark: 'device',
  colors: [{ id: 'sand', name: 'Sand', value: '#eeddcc', dark: '#443322' }, { id: 'muted', name: 'Muted', dark: '#aab0b8' }],
  shadow: [{ id: 'glow', name: 'Glow', value: '0 0 12px var(--site-c-sand), 0 1px 2px #00000033' }],
  gradient: [{ id: 'dawn', name: 'Dawn', value: 'linear-gradient(135deg, var(--site-c-sand), var(--site-paper))' }],
  classes: [
    { id: 'card', name: 'Card', style: { 'background-color': 'var(--site-surface)', padding: '20px', 'border-radius': 'var(--site-radius-m)', 'box-shadow': 'var(--site-shadow-glow)', 'mobile:padding': '10px', 'dark:border': '1px solid #556677' } },
    { id: 'loud', name: 'Loud', style: { 'font-weight': '700', padding: '28px', 'dark:color': '#ffcc00' } },
  ],
};

/** A page that uses block styles, effects, layers and values for dark mode. */
function styled(): Block {
  let n = 0;
  const block = (kind: string, props: Json, style: Record<string, string> = {}, children: Block[] = []): Block => ({ id: String(++n).padStart(26, '0'), kind, props, style, children });
  const words = (text: string, style: Record<string, string> = {}, props: Json = {}) => block('text', { text, ...props }, style);
  return block('section', { padding: 24 }, {}, [
    words('In a card', {}, { classes: 'card' }),
    words('Two styles, the later one wins', {}, { classes: 'loud card' }),
    words('A value of its own wins', { padding: '3px', color: '#884422' }, { classes: 'card loud' }),
    words('A gradient with a name', { 'background-image': 'var(--site-gradient-dawn)', 'background-size': 'cover', 'background-position': 'center' }),
    words('A fixed color behind it stays', { 'background-color': '#ffffff', padding: '12px' }),
    words('Unless it says so', { 'background-color': '#ffffff', 'dark:background-color': '#101820', 'dark:color': '#f0f0f0' }),
    words('Quiet', { color: 'var(--site-muted)', 'text-decoration': 'underline', 'text-decoration-color': 'var(--site-c-sand)' }),
    words('Some <mark>marked</mark> words', {}, { rich: true }),
    block('container', {}, { position: 'relative', height: '120px', overflow: 'hidden', 'border-left': '4px solid var(--site-accent)', 'border-bottom': '1px dashed #cc8844' }, [
      block('container', {}, { position: 'absolute', top: '10px', right: '10px', width: '40px', height: '40px', 'z-index': '2', 'background-color': 'var(--site-accent)', transform: 'rotate(12deg)', filter: 'blur(1px) saturate(1.4)', 'mix-blend-mode': 'multiply' }),
      words('Glass', { position: 'absolute', left: '0', bottom: '0', 'backdrop-filter': 'blur(4px)', opacity: '0.8' }),
    ]),
    block('button', { label: 'Go', href: '/', look: 'main' }, { 'hover:transform': 'translateY(-2px)', 'mobile:dark:opacity': '0.9' }),
  ]);
}

/** Compare a page full of styles with what visitors get, on a light device and on a dark one. */
export function compareStyles(browser: Browser, bin: string): Promise<Found> {
  return withSite(browser, bin, 'blank', async (site) => {
    const { base, editor, visitor, pages } = site;
    const home = pages.find((page) => !page.slug)!;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const address = `/api/editor/sites/${sites[0].id}`;
    const look = await call(editor, 'GET', `${address}/appearance`);
    await call(editor, 'PUT', `${address}/appearance`, { ...look, theme: SITE_CHROME.theme });
    const { revision } = await call<{ revision: number }>(editor, 'GET', `${address}/design`);
    await call(editor, 'PUT', `${address}/design`, { revision, own: DESIGN });
    const { root } = await call<{ root: Block }>(editor, 'GET', `/api/editor/pages/${home.id}`);
    await call(editor, 'POST', `${address}/pages/${home.id}/changes`, {
      keep: true,
      patch: [...root.children.map(({ id }) => ({ op: 'remove', id })), { op: 'insert', parent: root.id, index: 0, node: styled() }],
    });
    await publishAndVisit(site, home);
    const found: Found = { compared: 0, problems: [] };
    await visitor.emulateMedia({ colorScheme: 'light' });
    await editor.goto(`${base}/editor/?page=${home.id}#design`);
    await compareOpen(site, 'light', found);
    await visitor.emulateMedia({ colorScheme: 'dark' });
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    await canvas.getByText('Quiet', { exact: true }).click();
    await editor.getByRole('button', { name: 'In dark mode' }).click();
    await canvas.locator('html[data-mode=dark]').waitFor({ state: 'attached' });
    await compareOpen(site, 'dark', found);
    return found;
  });
}

/**
 * Design the page of an item, add text and a list of the other items to it, and compare it with what
 * visitors get, for an item with a picture and one without.
 */
export function compareTemplate(browser: Browser, bin: string): Promise<Found> {
  return withSite(browser, bin, 'every block', async (site) => {
    const { base, editor, visitor, pages } = site;
    const { sites } = await call<{ sites: { id: string }[] }>(editor, 'GET', '/api/editor/sites');
    const here = `/api/editor/sites/${sites[0].id}`;
    const { collections } = await call<{ collections: { id: string; slug: string }[] }>(editor, 'GET', `${here}/collections`);
    const posts = `/api/editor/collections/${collections.find((c) => c.slug === 'posts')!.id}`;
    await call(editor, 'PATCH', posts, { route: 'notes' });
    const template = await call<{ id: string; root: Block }>(editor, 'POST', `${posts}/templates`, {});
    await call(editor, 'PATCH', posts, { template_page_id: template.id });
    const photo = await upload(editor);
    await call(editor, 'POST', `${here}/pages/${template.id}/changes`, {
      keep: true,
      patch: [{ op: 'insert', parent: template.root.id, index: template.root.children.length, node: besides(await filesOf(editor, photo.src)) }],
    });
    // The menu leaves out what is not published.
    for (const page of pages) await publishAndVisit(site, page);
    await call(editor, 'POST', `/api/editor/pages/${template.id}/publish`);
    const { items } = await call<{ items: { id: string; slug: string }[] }>(editor, 'GET', `${posts}/items`);
    const found: Found = { compared: 0, problems: [] };
    for (const slug of ['alpha', 'beta']) {
      const path = `/notes/${slug}/`;
      for (let i = 0; (await visitor.goto(base + path))?.status() !== 200; i++) {
        if (i > 50) throw new Error(`${path} was not published`);
        await visitor.waitForTimeout(100);
      }
      await editor.goto(`${base}/editor/?page=${template.id}&as=${items.find((item) => item.slug === slug)!.id}#design`);
      await compareOpen(site, path, found);
    }
    return found;
  });
}

/**
 * Design the page of a note by hand: start it from the library, look at it with another note and with long
 * values, show the date as its heading, disconnect it, undo that from the canvas, and list the other notes
 * below it. Returns what the canvas showed at each step.
 */
export function designItems(browser: Browser, bin: string) {
  return withSite(browser, bin, 'journal', async ({ base, editor }) => {
    await addNotes(editor);
    await editor.goto(`${base}/editor/?tab=Templates`);
    await editor.locator('.item-designs').getByRole('button', { name: 'Set up the note layout' }).click();
    await editor.getByRole('dialog', { name: 'Set up the note layout' }).getByRole('button', { name: 'Start with this layout' }).click();
    const bar = editor.getByRole('toolbar', { name: 'Preview of the note page' });
    await bar.waitFor();
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    const title = canvas.getByRole('heading', { level: 1 });
    await bar.getByRole('button', { name: /^Choose the note to show/ }).click();
    await editor.getByRole('dialog', { name: 'Choose the note to show' }).getByRole('button', { name: /^Alpha/ }).click();
    await title.getByText('Alpha', { exact: true }).waitFor();
    await bar.getByRole('button', { name: 'Long' }).click();
    await title.getByText('Alpha Alpha').waitFor();
    await bar.getByRole('button', { name: 'Real' }).click();
    await title.getByText('Alpha', { exact: true }).waitFor();

    await title.click();
    await editor.getByRole('button', { name: 'Text shows Title. Change' }).click();
    await editor.getByRole('dialog', { name: 'Show a field' }).getByRole('button', { name: /^Published/ }).first().click();
    await title.getByText('2026').waitFor();
    const date = await title.innerText();
    await editor.getByRole('button', { name: 'Disconnect text' }).click();
    const text = editor.locator('textarea[aria-label="Text"]');
    await text.waitFor();
    const kept = await text.inputValue();
    // From here on the keyboard belongs to the canvas.
    await title.click();
    await editor.waitForTimeout(100);
    await canvas.locator('body').press('ControlOrMeta+z');
    await editor.getByRole('button', { name: /^Text shows Published/ }).waitFor();
    await canvas.locator('body').press('ControlOrMeta+z');
    await title.getByText('Alpha', { exact: true }).waitFor();

    await editor.locator('select[aria-label="Add block"]').selectOption({ label: 'List of posts' });
    await editor.getByLabel('Content type', { exact: true }).selectOption({ label: 'Notes' });
    const names = canvas.getByRole('heading', { level: 3 });
    await names.nth(1).waitFor();
    const all = (await names.allTextContents()).sort();
    await editor.getByRole('button', { name: 'Add a filter…' }).click();
    await editor.getByLabel('Comparison, filter 1').selectOption({ label: 'is not' });
    await editor.getByLabel('Value, filter 1').selectOption({ label: 'The note on this page' });
    await names.filter({ hasText: /^Alpha$/ }).waitFor({ state: 'detached' });
    await editor.evaluate(() => (globalThis as unknown as { __gesso: { flushPersist(): Promise<void> } }).__gesso.flushPersist());
    await editor.reload();
    await names.first().waitFor();
    return { date, kept, all, others: await names.allTextContents() };
  });
}

/**
 * Build a list of notes by hand: add the block, choose the collection, show one item, bind a link,
 * then undo and redo the lot. Returns the headings and links of the page that the canvas and a visitor end up with.
 */
export function buildList(browser: Browser, bin: string): Promise<Record<'canvas' | 'undone' | 'published', string[]>> {
  return withSite(browser, bin, 'journal', async (site) => {
    const { base, editor, visitor, pages } = site;
    const about = pages.find((page) => page.slug === 'about')!;
    await addNotes(editor);
    await editor.goto(`${base}/editor/?page=${about.id}#design`);
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    await canvas.getByRole('heading', { name: 'Written slowly.' }).waitFor();
    const add = (label: string) => editor.locator('select[aria-label="Add block"]').selectOption({ label });
    await add('List of posts');
    await editor.getByLabel('Content type', { exact: true }).selectOption({ label: 'Notes' });
    // It starts with a layout made from the fields.
    await canvas.getByRole('heading', { name: 'Alpha' }).waitFor();
    await editor.getByLabel('Number of items').fill('1');
    await editor.getByLabel('Number of items').press('Tab');
    // The note made last stays.
    await canvas.getByRole('heading', { name: 'Alpha' }).waitFor({ state: 'detached' });
    // A script is faster than the message from the canvas and the redraw, so wait for the panel each time.
    const selected = (kind: RegExp) => editor.locator('.d-kind', { hasText: kind }).waitFor();
    await canvas.getByRole('heading', { name: 'Beta' }).click();
    await selected(/^heading$/i);
    await add('Link');
    await selected(/^link$/i);
    await canvas.getByRole('button', { name: 'Connect' }).click();
    const menu = editor.getByRole('dialog', { name: 'Show a field' });
    await menu.getByRole('button', { name: /^Title/ }).first().click();
    await canvas.locator('a', { hasText: 'Beta' }).first().waitFor();
    const own = ':is(h1, h2, h3, a):not(.site-skip, .site-header *, .site-footer *)';
    const words = () => canvas.locator(own).allTextContents();
    const shown = await words();
    const undo = editor.getByRole('button', { name: 'Undo', exact: true });
    const redo = editor.getByRole('button', { name: 'Redo', exact: true });
    let steps = 0;
    for (; await undo.isEnabled(); steps++) await undo.click();
    await canvas.getByRole('heading', { name: 'Beta' }).waitFor({ state: 'detached' });
    const undone = await words();
    for (; steps > 0; steps--) await redo.click();
    await canvas.locator('a', { hasText: 'Beta' }).first().waitFor();
    await editor.evaluate(() => (globalThis as unknown as { __gesso: { flushPersist(): Promise<void> } }).__gesso.flushPersist());
    // Visitors get nothing until the site has a home page.
    await publishAndVisit(site, pages.find((page) => !page.slug)!);
    await publishAndVisit(site, about);
    const published = await visitor.locator(own).allTextContents();
    return { canvas: shown, undone, published };
  });
}

/**
 * Write a formatted text block by hand, in its place on the canvas: format a plain paragraph, add a list
 * and a film to it, undo from the keyboard, publish. Returns what the canvas and a visitor with the
 * site's own policy get.
 */
export function writeOnPage(browser: Browser, bin: string) {
  return withSite(browser, bin, 'journal', async (site) => {
    const { base, editor, pages } = site;
    const home = pages.find((page) => !page.slug)!;
    await editor.goto(`${base}/editor/?page=${home.id}#design`);
    const canvas = editor.frameLocator('iframe[title="Page canvas"]');
    await canvas.locator('[data-node-id]').first().waitFor();
    await editor.locator('select[aria-label="Add block"]').selectOption({ label: 'Text' });
    await editor.locator('textarea[aria-label="Text"]').fill('Fish & chips');
    await editor.getByRole('button', { name: 'Add formatting' }).click();
    await editor.getByRole('textbox', { name: 'Text', exact: true }).waitFor();
    await canvas.getByText('Fish & chips').dblclick();
    const text = canvas.getByRole('textbox', { name: 'Text of this block' });
    await text.waitFor();
    await editor.keyboard.press('ControlOrMeta+a');
    await editor.keyboard.press('ArrowRight');
    await editor.keyboard.press('Enter');
    await editor.keyboard.type('- Salt');
    // The history of the page counts a pause as the end of a step.
    await editor.waitForTimeout(1000);
    await editor.keyboard.type(' and sand');
    const line = text.locator('li');
    const typed = await line.innerText();
    await editor.keyboard.press('ControlOrMeta+z');
    await line.getByText('Salt', { exact: true }).waitFor();
    await editor.keyboard.press('Shift+ControlOrMeta+z');
    await line.getByText(typed).waitFor();
    await editor.keyboard.press('ControlOrMeta+z');
    await line.getByText('Salt', { exact: true }).waitFor();
    await editor.keyboard.press('Enter');
    await editor.keyboard.press('Enter');
    await text.evaluate((el) => {
      const data = new DataTransfer();
      data.setData('text/plain', 'https://youtu.be/dQw4w9WgXcQ');
      el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    });
    const block = canvas.locator('.gesso-rich', { hasText: 'Fish & chips' });
    await block.locator('[data-card]').waitFor();
    await editor.keyboard.press('Escape');
    await text.waitFor({ state: 'detached' });
    const card = await block.locator('[data-card]').innerText();
    const shown = await block.locator('p, li').first().innerText();
    await editor.evaluate(() => (globalThis as unknown as { __gesso: { flushPersist(): Promise<void> } }).__gesso.flushPersist());
    await publishAndVisit(site, home);
    const reader = await browser.newContext();
    try {
      // The film is answered here. Nothing leaves the machine.
      await reader.route(
        (url) => url.hostname !== 'localhost',
        (route) =>
          new URL(route.request().url()).hostname === 'www.youtube-nocookie.com'
            ? route.fulfill({ contentType: 'text/html', body: '<p>Playing</p>' })
            : route.abort(),
      );
      const page = await reader.newPage();
      await page.goto(base);
      const article = page.locator('.gesso-rich', { hasText: 'Fish & chips' });
      await article.locator('iframe').scrollIntoViewIfNeeded();
      const film = await article.frameLocator('iframe').locator('p').innerText();
      return { typed, card, shown, film, list: await article.locator('li').allInnerTexts() };
    } finally {
      await reader.close();
    }
  });
}
