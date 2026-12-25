import { describe, expect, it } from 'vitest';
import grammar from '../../../crates/gesso-core/src/grammar.json';
import registry from '../../../crates/gesso-core/src/blocks.json';
import type { Node } from '../state/types';
import { apart, describeBlocks, describeSettings, gistOf, gistOfDetails, picksOf, styleName, wordDiff } from './describe';

const page = (...children: Node[]): Node => ({ id: 'root', kind: 'page', props: {}, children });
const text = (id: string, value: string, more: Partial<Node> = {}) =>
  ({ id, kind: 'text', props: { text: value }, children: [], ...more }) as Node;
const section = (id: string, ...children: Node[]): Node => ({ id, kind: 'section', props: {}, children });

describe('what a reviewer reads', () => {
  it('shows the words, the link and the style before and after', () => {
    const button = (label: string, href: string, color: string): Node => ({
      id: 'b', kind: 'button', props: { label, href }, style: { color, 'mobile:font-size': '14px' }, children: [],
    });
    const [change] = describeBlocks(page(button('Buy', '/shop', '#000')), page(button('Order', '/order', '#fff')));
    expect(change).toMatchObject({ kind: 'edited', title: 'Button · Order' });
    expect(change.details).toEqual([
      { what: 'Label', before: 'Buy', after: 'Order' },
      { what: 'Link', before: '/shop', after: '/order' },
      { what: 'Color', before: '#000', after: '#fff', css: true },
    ]);
  });

  it('says of which thing and in which column a price is', () => {
    const cell = (id: string, value: string, style?: object) => text(id, value, { ...(style && { style }) } as Partial<Node>);
    const line = (id: string, ...cells: Node[]) => ({ id, kind: 'container', props: {}, children: cells }) as Node;
    const wine = (bottle: string, name = 'Douro red', style?: object) => page(section('s',
      { id: 'w', kind: 'table', props: { repeats: 'line', head: true }, children: [
        line('h', cell('h1', 'Wine'), cell('h2', 'Glass'), cell('h3', 'Bottle')),
        line('d', cell('d1', name), cell('d2', '7.00', style), cell('d3', bottle)),
      ] } as Node,
      { id: 'm', kind: 'container', props: { repeats: 'dish' }, children: [line('l', cell('l1', 'Shoulder of lamb'), cell('l2', bottle))] } as Node));
    const said = (now: Node) => describeBlocks(wine('26.00'), now).map(({ title, of }) => [title, of]);
    expect(said(wine('28.00'))).toEqual([['Douro red · Bottle', 'Douro red · Bottle'], ['Shoulder of lamb', 'Shoulder of lamb']]);
    // The words that name the entry are said in full.
    expect(said(wine('26.00', 'Douro tinto'))).toEqual([['Text · Douro tinto', undefined]]);
    expect(said(wine('26.00', 'Douro red', { color: 'red' }))).toEqual([['Douro red · Glass', 'Douro red · Glass']]);
  });

  it('calls the look of a shared part by its name where that is known', () => {
    const part = (variant?: string): Node => ({ id: 'p', kind: 'part', props: { part: 'x', ...(variant && { variant }) } as never, children: [] });
    const said = (names?: Record<string, string>) => describeBlocks(page(part()), page(part('night')), names)[0].details;
    expect(said({ night: 'After dark' })).toEqual([{ what: 'Look of the shared part', before: '', after: 'After dark' }]);
    expect(said()).toEqual([{ what: 'Look of the shared part', before: '', after: 'night' }]);
  });

  it('strips markup from the words and still mentions new formatting', () => {
    const rich = (value: string) => page(text('t', value, { props: { text: value, rich: true } } as Partial<Node>));
    expect(describeBlocks(rich('A <b>calm</b> room &amp; view'), rich('A calm house &amp; view'))[0].details).toEqual([
      { what: 'Text', before: 'A calm room & view', after: 'A calm house & view' },
    ]);
    expect(describeBlocks(rich('A calm room'), rich('A <b>calm</b> room'))[0].details[0].what).toBe('Text formatting');
  });

  it('says where a link in a text leads, when that changes and when it is new', () => {
    const rich = (value: string) => page(text('t', value, { props: { text: value, rich: true } } as Partial<Node>));
    const link = (href: string) => `<p>See <a class="x" href="${href}">our prices</a>.</p>`;
    expect(describeBlocks(rich(link('/prices')), rich(link('/shop?a=1&amp;b=2')))[0].details).toEqual([
      { what: 'Text', before: 'See our prices (/prices).', after: 'See our prices (/shop?a=1&b=2).' },
    ]);
    const added = page(section('s', text('t', link('/prices')), { id: 'b', kind: 'button', props: { label: 'Buy', href: '/shop' }, children: [] } as Node));
    expect(describeBlocks(page(), added)[0].details[0].after).toBe('See our prices (/prices).\nBuy (/shop)');
    expect(describeBlocks(page(), page(text('t', '<p><a href="https://a.test">https://a.test</a></p>')))[0].details[0].after).toBe('https://a.test');
  });

  // How many blocks are inside says nothing to a reader: the first words do.
  it('names a new or removed block once, with everything inside it', () => {
    const before = page(section('old', text('o1', 'Old words')));
    const after = page(section('new', text('n1', 'First'), section('inner', text('n2', 'Second'))));
    expect(describeBlocks(before, after)).toEqual([
      { id: 'new', kind: 'added', title: 'Section · First', details: [{ what: 'Text', before: '', after: 'First\nSecond' }] },
      { id: 'old', kind: 'removed', title: 'Section · Old words', details: [{ what: 'Text', before: 'Old words', after: '' }] },
    ]);
  });

  it('names an entry of a list by what it is', () => {
    const prices = (...rows: Node[]): Node => ({ id: 'list', kind: 'container', props: { repeats: 'price' }, children: rows });
    const row = (id: string, name: string, amount: string): Node => ({ id, kind: 'container', props: {}, children: [text(id + '1', name), text(id + '2', amount)] });
    const [change] = describeBlocks(page(prices(row('a', 'Cut', '€40'))), page(prices(row('a', 'Cut', '€40'), row('b', 'Balayage', '€90'))));
    expect(change).toMatchObject({ kind: 'added', title: 'Price · Balayage' });
  });

  it('cuts a long title between two words', () => {
    const long = 'North Studio is a small practice for books, and it sets type for sites too';
    const [change] = describeBlocks(page(text('t', 'Old')), page(text('t', long)));
    expect(change.title).toBe('Text · North Studio is a small practice for books, and it…');
    expect(change.details[0].after).toBe(long);
  });

  it('says when a block only moved, and adds the move to its other changes', () => {
    const before = page(text('a', 'A'), text('b', 'B'));
    expect(describeBlocks(before, page(text('b', 'B'), text('a', 'A'))).map(({ kind }) => kind)).toEqual(['moved', 'moved']);
    const [b] = describeBlocks(before, page(text('b', 'New'), text('a', 'A')));
    expect(b.kind).toBe('edited');
    expect(b.details.map(({ what }) => what)).toEqual(['Text', 'Position']);
    expect(describeBlocks(before, before)).toEqual([]);
  });

  it('says what a block shows from a collection, and which items a list has', () => {
    const list = (binding: Node['binding']): Node => ({ id: 'l', kind: 'collection-list', props: {}, binding, children: [] }) as Node;
    const before = list({ collection: 'posts', list: { limit: 3, sort: [{ field: 'published' }] } });
    const after = list({
      collection: 'posts',
      list: { limit: 3, sort: [{ field: 'published', dir: 'desc' }], filter: [{ field: 'topic', op: 'eq', value: 'Green' }, { field: '$slug', op: 'ne', value: '$current' }], per_page: 6, empty: 'Nothing yet' },
    });
    expect(describeBlocks(page(before), page(after))[0].details).toEqual([
      { what: 'Order', before: 'published, first to last', after: 'published, last to first' },
      { what: 'Only items where', before: '', after: 'topic is Green and last part of the address is not the item shown' },
      { what: 'Items on a page', before: '', after: '6' },
      { what: 'Text when nothing matches', before: '', after: 'Nothing yet' },
    ]);
    const link = (binding: Node['binding'], format?: string) =>
      ({ id: 'k', kind: 'link', props: { text: 'Read', href: '', ...(format && { format }) }, binding, children: [] }) as Node;
    const old = link({ collection: 'posts', field: 'published', href: '$url' }, 'date:iso');
    expect(describeBlocks(page(old), page(link({ collection: 'posts', field: 'author.title', props: { href: 'shop' } }, 'date:long')))[0].details).toEqual([
      { what: 'Written as', before: '2027-03-04', after: '4 March 2027' },
      { what: 'Shows field', before: 'published', after: 'author title' },
      { what: 'Links to', before: 'address', after: 'shop' },
    ]);
    // The same connection, read from another answer of the server.
    expect(describeBlocks(page(old), page(structuredClone(old)))).toEqual([]);
    expect(describeBlocks(page(), page(before))[0].details).toContainEqual({ what: 'Content type', before: '', after: 'posts' });
  });

  it('compares the settings that visitors and search engines see', () => {
    const live = { title: 'About', slug: 'about', metadata: { description: '', noindex: false, redirects: [] } };
    const draft = { title: 'About us', slug: 'about', metadata: { description: 'Who we are', noindex: true, redirects: ['team'] } };
    expect(describeSettings(live, draft)).toEqual([
      { what: 'Page title', before: 'About', after: 'About us' },
      { what: 'Short description', before: '', after: 'Who we are' },
      { what: 'Hidden from search engines', before: 'No', after: 'Yes' },
      { what: 'Old addresses that lead here', before: '', after: '/team' },
    ]);
    expect(describeSettings(live, live)).toEqual([]);
  });
});

it('names styles by screen width', () => {
  expect(styleName('background-color')).toBe('Background color');
  expect(styleName('tablet:padding-top')).toBe('Padding top on tablets');
  expect(styleName('hover:color')).toBe('Color while pointed at');
  expect(styleName('mobile:focus:color')).toBe('Color on phones with the keyboard focus');
  expect(styleName('mobile:dark:hover:color')).toBe('Color on phones in dark mode while pointed at');
  // Two styles that differ only in their moment never read the same.
  const moments = ['', 'dark:', ...grammar.states.map(({ id }) => id + ':')];
  expect(new Set(moments.map((when) => styleName(when + 'opacity'))).size).toBe(moments.length);
});

it('says what a page says itself in a shared part', () => {
  const part = (text?: string): Node => ({ id: 'q', kind: 'part', props: { part: 'x', ...(text && { own: { a: { text } } }) }, children: [] });
  const page = (block: Node): Node => ({ id: 'p', kind: 'page', props: {}, children: [block] });
  expect(describeBlocks(page(part()), page(part('Come <b>by</b>')))[0].details).toEqual([{ what: 'What this page says itself', before: '', after: 'Come by' }]);
});

it('says where a link of its own in a shared part leads', () => {
  const part = (own: object): Node => ({ id: 'q', kind: 'part', props: { part: 'x', own } as never, children: [] });
  const [{ details }] = describeBlocks(page(part({ a: { text: 'Call' } })), page(part({ a: { text: '<a href="https://x.test/">Call</a>' }, b: { href: 'https://y.test/' } })));
  expect(details[0]!.after).toBe('Call (https://x.test/)\nhttps://y.test/');
});

it('says what a look of a shared part changes', () => {
  const line = (looks?: object): Node => ({ id: 't', kind: 'text', props: { text: 'Open', shared: { name: 'Line', ...(looks && { looks }) } } as never, children: [] });
  const part = (block: Node): Node => ({ id: 'p', kind: 'page', props: { variants: [{ id: 'night', name: 'Night' }] } as never, children: [block] });
  const [{ details }] = describeBlocks(part(line({ night: { look: 'lead', style: { 'dark:color': '#eee' } } })), part(line({ night: { look: 'small', style: { 'dark:color': null }, hidden: true } })));
  expect(details).toEqual([
    { what: 'Night: Style of the site', before: 'lead', after: 'small' },
    { what: 'Night: Color in dark mode', before: '#eee', after: 'None' },
    { what: 'Night: Left out', before: '', after: 'Yes' },
  ]);
});

it('speaks of every property that a block can have', () => {
  const some: Record<string, unknown> = { text: 'x', url: '/x', flag: true, length: 3, number: 3, own: { a: { text: 'x' } }, shared: { name: 'x' }, variants: [{ id: 'x', name: 'x' }], format: 'number:0' };
  for (const [kind, { props }] of Object.entries(registry)) {
    for (const [name, { type }] of Object.entries(props as Record<string, { type: string }>)) {
      const block = (own: object) => page({ id: 'b', kind, props: own, children: [] } as unknown as Node);
      const [change] = describeBlocks(block({}), block({ [name]: some[type] ?? 'x' }));
      expect(change?.details.length, `${kind}.${name}`).toBeGreaterThan(0);
    }
  }
});

it('marks only the words that differ', () => {
  expect(wordDiff('A calm room with a view', 'A quiet house with a view')).toEqual({
    start: 'A ', was: 'calm room', now: 'quiet house', end: ' with a view',
  });
  expect(wordDiff('one', 'one two')).toEqual({ start: 'one', was: '', now: ' two', end: '' });
  expect(wordDiff('a a', 'a')).toEqual({ start: 'a', was: ' a', now: '', end: '' });
});

describe('a change in a few words', () => {
  it('says the first change of the words, and how many more there are', () => {
    const price = (value: string, color: string) => page(text('a', 'Cuts', { style: { color } }), text('b', value));
    expect(gistOf(price('€4', '#000'), price('€48', '#000'))).toBe('“€4” is now “€48”');
    expect(gistOf(price('€4', '#000'), price('€48', '#fff'))).toBe('“€4” is now “€48”, and 1 more');
    expect(gistOf(price('€4', '#000'), price('€4', '#000'))).toBe('');
  });
  it('names what came, what went and what only looks different', () => {
    const [short, long] = [page(text('a', 'Cuts')), page(text('a', 'Cuts'), text('b', 'Colour'))];
    expect(gistOf(short, long)).toMatch(/^New: .*Colour$/);
    expect(gistOf(long, short)).toMatch(/^Removed: .*Colour$/);
    expect(gistOf(short, page(text('a', 'Cuts', { style: { color: '#fff' } })))).toMatch(/^Changed: .*Cuts$/);
  });
  it('begins a long text shortly before the place where it differs', () => {
    const long = 'We are open from Tuesday to Saturday and on the first Sunday of';
    const [was, is] = apart(`${long} May`, `${long} June`);
    expect([was, is]).toEqual(['…Sunday of May', '…Sunday of June']);
  });
  it('tells a field that was empty from one that was changed', () => {
    expect(gistOfDetails([{ what: 'Title', before: '', after: 'Spring' }])).toBe('New: Spring');
    expect(gistOfDetails([{ what: 'Cover', before: '/a.png', after: '/b.png', image: true }, { what: 'Title', before: 'A', after: '' }])).toBe('Changed: Cover, and 1 more');
    expect(gistOfDetails([])).toBe('');
  });
});

// A section is called by its first words, here as in the review of a suggestion.
it('offers each block that can be put back by itself, with its section and what became of it', () => {
  const then = page(section('a', text('t', 'Bread €3'), text('gone', 'Cake')), section('b', text('m', 'Tea')));
  const now = page(section('a', text('m', 'Tea'), text('t', 'Bread €4')), section('b'), section('new', text('n', 'Hours')));
  expect(picksOf(then, now)).toEqual([
    { id: 'm', title: 'Text · Tea', said: 'Moved since then. It goes back to its place.' },
    { id: 't', title: 'Text · Bread €4', said: '“Bread €3” is now “Bread €4”', inside: 'Tea' },
    { id: 'new', title: 'Section · Hours', said: 'New since then. It goes away.' },
    { id: 'gone', title: 'Text · Cake', said: 'Gone since then. It comes back.', inside: 'Bread €3' },
  ]);
  expect(picksOf(now, now)).toEqual([]);
});
