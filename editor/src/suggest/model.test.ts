import { expect, it, vi } from 'vitest';
import type { Node } from '../state/types';
import { clashText, describeParts, isLoaded, isTouched, keepable, mayGoOnline, plain, publishKept, whereItStands, withoutOutside, type Doc } from './model';

const doc = (more: Partial<Doc>): Doc => ({
  id: 'a', kind: 'page', title: 'Home', address: '/', status: 'proposed', draft: false, since: null, clashes: [], rest: true, edited: true, revision: 1, parts: [], problems: [], ...more,
});
const live = { public: true, pending: 'none', goesLiveAt: null, review: null, unreadBy: null } as const;
const clash = { node: 'n', field: 'text', gone: false, old: 'a', suggested: 'b', current: 'c' };
const image = (src: string): Node => ({ id: 'i', kind: 'image', props: { src, alt: 'A rose' }, children: [] });

it('puts a box with the whole address in the place of a picture from another site', () => {
  const found = new Set<string>();
  const url = 'https://pics.test/a.png?words=of+a+draft';
  const page: Node = { id: 'p', kind: 'page', props: {}, children: [image(url), image('/media/a.png'), image('\\\\pics.test/b.png')] };
  const drawn = withoutOutside(page, {}, found);
  expect([...found]).toEqual([url, '\\\\pics.test/b.png']);
  expect(drawn.children.map(({ kind }) => kind)).toEqual(['text', 'image', 'text']);
  expect(JSON.stringify(drawn.children[0]!.props)).toContain(url);
  const loaded = withoutOutside(page, { [url]: 'data:image/png;base64,AA==' }, new Set());
  expect(loaded.children[0]!.props).toEqual({ src: 'data:image/png;base64,AA==', alt: 'A rose' });
});

it('finds pictures in formatted text, and cannot be tricked into writing tags', () => {
  const found = new Set<string>();
  const text = '<p>Hi <img src="https://pics.test/?a=1&amp;b=&lt;b&gt;" alt="x"> there</p><img src="/media/a.png">';
  const drawn = withoutOutside({ id: 't', kind: 'text', props: { text }, children: [] }, {}, found);
  expect([...found]).toEqual(['https://pics.test/?a=1&b=<b>']);
  const { text: words } = drawn.props as { text: string };
  expect(words).not.toContain('pics.test/?a=1&b=<b>');
  expect(words).toContain('a=1&amp;b=&lt;b&gt;');
  expect(words).toContain('<img src="/media/a.png">');
});

it('says where an embed leads', () => {
  const drawn = withoutOutside({ id: 'e', kind: 'embed', props: { href: 'https://youtu.be/dQw4w9WgXcQ', text: 'Our film' }, children: [] }, {}, new Set());
  expect(drawn.props).toMatchObject({ text: 'Our film · https://youtu.be/dQw4w9WgXcQ' });
});

it('keeps with all others only what replaces no text of a person', () => {
  const docs = [doc({ id: 'a' }), doc({ id: 'b', clashes: [clash], rest: false }), doc({ id: 'c', clashes: [clash] }), doc({ id: 'd', status: 'undone' })];
  expect(keepable(docs).map(({ id }) => id)).toEqual(['a', 'c']);
  expect(mayGoOnline(docs)).toBe(false);
  expect(mayGoOnline([doc({ standing: live })])).toBe(true);
  expect(mayGoOnline([doc({ standing: live, clashes: [clash], rest: false })])).toBe(false);
});

it('says of a decided suggestion only what is true', () => {
  const kept = doc({ status: 'kept', standing: { ...live, pending: 'changes' } });
  const online = doc({ status: 'kept', standing: live });
  expect(whereItStands({ state: 'kept', docs: [kept, online] })).toContain('once you publish');
  expect(whereItStands({ state: 'kept', docs: [online] })).toContain('it is online');
  expect(whereItStands({ state: 'partly_kept', docs: [online, doc({ status: 'undone' })] })).toContain('A part of this');
  expect(whereItStands({ state: 'expired', docs: [doc({})] })).toContain('expired');
});

it('reads values of the site one line for each', () => {
  expect(plain([{ label: 'Shop', href: '/shop', children: [{ label: 'Roses', href: '/roses' }] }])).toBe('Shop → /shop\nRoses → /roses');
  expect(plain([{ from: '/old', to: '/new' }])).toBe('/old → /new');
  expect(describeParts([{ kind: 'field', name: 'slug', before: '', after: 'roses' }, { kind: 'trash', name: '', before: null, after: null }])).toEqual([{ what: 'Address', before: '/', after: '/roses' }]);
  expect(clashText('<p>Hi &amp; bye</p><p>You</p>')).toBe('Hi & bye\nYou');
});

it('publishes what needs no question, and says why the rest stays', async () => {
  const checks = (more: object) => ({ seen: 's', findings: [], drafts: [], standing: live, waiting: [], review: false, atOnce: true, ...more });
  const sent: string[] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string, { method }: RequestInit) => {
    sent.push(`${method} ${url}`);
    return Response.json(url.includes('/b/') ? checks({ atOnce: false, review: true }) : url.endsWith('/checks') ? checks({}) : { standing: live });
  });
  const out = await publishKept([doc({ status: 'kept' }), doc({ id: 'b', status: 'kept' }), doc({ id: 'c' })]);
  vi.unstubAllGlobals();
  expect(out).toEqual({ a: { online: true }, b: { online: false, why: 'Somebody else has to approve it first.' } });
  expect(sent).toEqual(['GET /api/editor/pages/a/checks', 'POST /api/editor/pages/a/publish', 'GET /api/editor/pages/b/checks']);
});

it('leaves out what somebody may not keep, and asks about a title that a person wrote over', () => {
  const title = { kind: 'field', name: 'title', before: 'Prices', after: 'Our prices', now: 'All prices' };
  expect(keepable([doc({ kind: 'site', lacks: 'design' }), doc({ id: 'b' })]).map(({ id }) => id)).toEqual(['b']);
  expect(isTouched(doc({ parts: [title] }))).toBe(true);
  expect(keepable([doc({ parts: [title], rest: false })])).toEqual([]);
  // The menu has no text to choose: it stays as it is.
  expect(isTouched(doc({ kind: 'site', parts: [{ ...title, kind: 'menu' }] }))).toBe(false);
});

it('says where the menu and the look stand', () => {
  const site = (stands: Doc['stands']) => [doc({ kind: 'site', status: 'kept', stands }), doc({ kind: 'media', status: 'undone' })];
  expect(whereItStands({ state: 'kept', docs: site('online') })).toContain('it is online');
  const draft = doc({ status: 'kept', standing: { ...live, pending: 'changes' } });
  expect(whereItStands({ state: 'kept', docs: [draft, ...site('online')] })).toContain('visitors see them once you publish');
  expect(whereItStands({ state: 'kept', docs: [draft, ...site('waiting')] })).toContain('waits for an approval. The texts are in the draft');
  expect(whereItStands({ state: 'kept', docs: site('waiting') })).toContain('waits for an approval');
  expect(whereItStands({ state: 'kept', docs: site('changed') })).toContain('changed it again');
});

it('draws a box for a file that comes with the suggestion, until it is here', () => {
  const url = 'https://pics.test/rose.jpg?words=of+a+draft';
  const file = { standsFor: '/media/ab.file', path: null, url };
  const draw = (one: typeof file | { standsFor: string; path: string | null; url: null }, loaded = {}) => {
    const found = new Set<string>();
    const page = withoutOutside({ id: 'p', kind: 'page', props: {}, children: [image('/media/ab.file')] }, loaded, found, [one]);
    return { props: page.children[0]!.props as Record<string, string>, found: [...found] };
  };
  expect(draw(file).props.text).toContain(url);
  expect(draw(file).found).toEqual([url]);
  expect(draw(file, { [url]: 'data:image/png;base64,AA==' }).props.src).toBe('data:image/png;base64,AA==');
  const sent = draw({ standsFor: '/media/ab.file', path: null, url: null });
  expect([sent.props.text, sent.found]).toEqual(['This picture comes with the suggestion. The app has not sent it yet.', []]);
  expect([isLoaded(doc({ file })), isLoaded(doc({ file: { ...file, path: '/media/cd.jpg' } })), isLoaded(doc({}))]).toEqual([false, true, true]);
});

it('names a value of the look as the screen "Design" does, and shows what a menu holds', () => {
  const color = { kind: 'design', name: 'color.accent', title: 'Accent', before: '#000000', after: '#0c6b4d' };
  expect(describeParts([color])).toEqual([{ what: 'Accent', before: '#000000', after: '#0c6b4d', color: true }]);
  expect(plain([{ label: 'Shop', to: '/shop' }, { label: 'Roses', to: '/roses', under: 'Shop' }])).toBe('Shop → /shop\n    Roses → /roses');
  expect(describeParts([{ kind: 'file', name: '', before: null, after: { name: 'rose.jpg', alt: 'A rose', url: 'https://pics.test' } }])).toEqual([{ what: 'Description of the picture', before: '', after: 'A rose' }]);
});
