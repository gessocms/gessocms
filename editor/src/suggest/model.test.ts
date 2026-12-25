import { expect, it, vi } from 'vitest';
import type { Node } from '../state/types';
import { atOnce, byHost, clashText, describeParts as partsOf, forecast, howMuch, isLoaded, isTouched, keepable, plain, publishable, publishBack, publishDrafts, stops, whereItStands, withoutOutside, type Doc } from './model';

const doc = (more: Partial<Doc>): Doc => ({
  id: 'a', kind: 'page', title: 'Home', address: '/', status: 'proposed', draft: false, since: null, clashes: [], rest: true, edited: true, revision: 1, parts: [], problems: [], changes: 1, still: false, others: [], approval: false, ...more,
});
const live = { public: true, pending: 'none', goesLiveAt: null, review: null, unreadBy: null } as const;
const clash = { node: 'n', field: 'text', gone: false, old: 'a', suggested: 'b', current: 'c' };
/** What it says, without the name that a decision about it goes by. */
const describeParts = (parts: Doc['parts']) => partsOf(parts).map(({ key: _, ...said }) => said);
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
  expect(publishable(docs).map(({ id }) => id)).toEqual(['a', 'c']);
  expect(publishable([doc({ kind: 'site' }), doc({ trashed: true }), doc({ clashes: [clash], rest: false })])).toEqual([]);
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
  expect(partsOf([{ kind: 'field', name: 'slug', before: '', after: 'roses' }])[0]!.key).toBe('field:slug');
  expect(clashText('<p>Hi &amp; bye</p><p>You</p>')).toBe('Hi & bye\nYou');
});

it('says what a value of the whole site is and what it would be', () => {
  const part = (name: string, title: string, before: unknown, after: unknown) => ({ kind: 'design', name, title, before, after });
  expect(describeParts([
    part('dark.accent', 'Accent, in dark mode', '#111111', '#222222'),
    part('dark', 'Dark mode for visitors', 'off', 'choice'),
    part('color.mine', 'Sea', null, '#0000ff'),
    { ...part('header.switch', 'Switch between light and dark', null, 'yes'), kind: 'header' },
  ])).toEqual([
    { what: 'Accent, in dark mode', before: '#111111', after: '#222222', color: true },
    { what: 'Dark mode for visitors', before: 'No', after: 'When their device is dark, or they choose it' },
    { what: 'Sea', before: '', after: '#0000ff', color: true },
    { what: 'Switch between light and dark', before: '', after: 'Yes' },
  ]);
});

it('publishes what needs no question, and says why the rest stays', async () => {
  const checks = (more: object) => ({ seen: 's', findings: [], drafts: [], standing: live, waiting: [], review: false, atOnce: true, ...more });
  const sent: string[] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string, { method }: RequestInit) => {
    sent.push(`${method} ${url}`);
    return Response.json(url.includes('/b/') ? checks({ atOnce: false, review: true }) : url.endsWith('/checks') ? checks({}) : { standing: live });
  });
  const out = await publishDrafts([doc({ status: 'kept' }), doc({ id: 'b', status: 'kept' })]);
  vi.unstubAllGlobals();
  expect(out).toEqual({ a: { online: true }, b: { online: false, why: 'Somebody else has to approve it first.' } });
  expect(sent).toEqual(['GET /api/editor/pages/a/checks', 'POST /api/editor/pages/a/publish', 'GET /api/editor/pages/b/checks']);
});

it('puts back what visitors read before, also with words of the example', async () => {
  const price = { code: 'sample_fact', level: 'warn', title: 'Not yours yet', message: 'Still from the example: 1 price.', samples: [{ what: 'price', text: '€3.80' }] };
  let checks: object = { seen: 's', findings: [price], drafts: [], standing: live, waiting: [], review: false, plan: null, atOnce: false };
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string) => Response.json(url.endsWith('/checks') ? checks : { standing: live }));
  const back = [doc({ status: 'undone', still: true })];
  expect((await publishDrafts(back)).a).toEqual({ online: false, why: price.message });
  expect((await publishBack(back)).a).toEqual({ online: true });
  checks = { ...checks, waiting: [{ name: 'Ana', agent: false, edits: 1, at: 1 }] };
  expect((await publishBack(back)).a!.online).toBe(false);
  vi.unstubAllGlobals();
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
  const menu = { kind: 'menu', name: '', before: [], after: [{ label: 'Shop', to: '/shop' }] };
  const site = (stands: Doc['stands']) => [doc({ kind: 'site', status: 'kept', stands, parts: [menu] }), doc({ kind: 'media', status: 'undone' })];
  expect(whereItStands({ state: 'kept', docs: site('online') })).toContain('it is online');
  const draft = doc({ status: 'kept', standing: { ...live, pending: 'changes' } });
  expect(whereItStands({ state: 'kept', docs: [draft, ...site('online')] })).toBe('This was kept. The menu is online. “Home” is in the draft now, and visitors see it once you publish.');
  expect(whereItStands({ state: 'kept', docs: [draft, ...site('waiting')] })).toBe('This was kept. The menu waits for an approval, and visitors see it after that. “Home” is in the draft now, and visitors see it once you publish.');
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

it('names what is online and what is a draft, and says when visitors read what was taken back', () => {
  const draft = doc({ status: 'kept', title: 'Prices', standing: { ...live, pending: 'changes' } });
  const both = { state: 'kept', docs: [doc({ status: 'kept', standing: live }), draft] } as const;
  expect(whereItStands({ ...both, docs: [...both.docs] })).toBe('This was kept. “Home” is online. “Prices” is in the draft now, and visitors see it once you publish.');
  const color = doc({ kind: 'site', status: 'kept', stands: 'online', parts: [{ kind: 'design', name: 'color.accent', before: '#000', after: '#fff' }] });
  expect(whereItStands({ state: 'kept', docs: [draft, color] })).toContain('The design is online.');
  const undone = doc({ status: 'undone', still: true, standing: { ...live, pending: 'changes' } });
  expect(whereItStands({ state: 'discarded', docs: [undone] })).toContain('Visitors still read it');
  // Nothing of it is kept, and nobody has changed it again.
  expect(whereItStands({ state: 'published', docs: [doc({ status: 'undone' }), { ...color, status: 'undone', stands: undefined }] })).toBe('This was discarded or taken back.');
  const entry = doc({ kind: 'site', status: 'kept', stands: 'online', parts: [{ kind: 'menu', name: '', before: [], after: [{ label: 'Shop', to: '/shop' }] }] });
  const shop = doc({ status: 'kept', draft: true, title: 'Shop', address: '/shop', standing: { ...live, public: false } });
  expect(whereItStands({ state: 'kept', docs: [shop, entry] })).toContain('appears once its page is online');
});

it('says before anybody presses what would stay a draft, and why', () => {
  const live1 = doc({ standing: live });
  expect(stops(live1)).toBe('');
  expect(stops(doc({ draft: true, standing: { ...live, public: false } }))).toContain('its own Publish button');
  expect(stops(doc({ standing: live, approval: true }))).toContain('approve');
  expect(stops(doc({ standing: live, others: [{ name: 'Ben', you: false, edits: 1, at: 1 }] }))).toContain('Ben');
  // Whether what is to look at keeps a page back is up to the checks of publishing.
  expect(stops(doc({ standing: live, problems: ['3 prices are still from an example.'] }))).toBe('');
  expect(stops(doc({ standing: live, others: [{ name: 'Ana', you: true, edits: 1, at: 1 }] }))).toBe('');
});

it('asks what publishing would ask before it promises that a page goes online', async () => {
  const checks = { seen: 's', findings: [], drafts: [], standing: live, waiting: [], review: false, atOnce: true };
  const elsewhere = { code: 'same_elsewhere', level: 'warn', title: '', message: 'You changed +351 here. It is still on “Home”.' };
  const sent: string[] = [];
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string) => {
    sent.push(url);
    return Response.json(url.includes('/of/b/') ? { ...checks, atOnce: false, findings: [elsewhere] } : checks);
  });
  const { signal } = new AbortController();
  const why = [doc({ standing: live }), doc({ id: 'b', standing: live }), doc({ id: 'c', standing: live, approval: true })].map((one) => forecast('s', 'ch_1', one, signal));
  expect(await Promise.all(why)).toEqual(['', elsewhere.message, 'Somebody else has to approve it first.']);
  vi.unstubAllGlobals();
  expect(sent).toEqual(['/api/editor/sites/s/changes/ch_1/of/a/checks', '/api/editor/sites/s/changes/ch_1/of/b/checks']);
});

it('takes older words of the same person for no change in the meantime', async () => {
  const checks = { seen: 's', findings: [], drafts: [], standing: live, waiting: [], review: false, atOnce: true };
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('fetch', async (url: string) => Response.json(url.endsWith('/checks') ? checks : { standing: live }));
  const mine = (edits: number, at: number) => doc({ status: 'kept', standing: live, others: [{ name: 'Ana', you: true, edits, at }] });
  // Keeping a removal can bring words back into the draft that visitors do not see.
  expect((await publishDrafts([mine(2, 5)], [mine(1, 5)], 9)).a).toEqual({ online: true });
  expect((await publishDrafts([mine(1, 5)], [doc({ standing: live })], 9)).a).toEqual({ online: true });
  expect((await publishDrafts([mine(1, 10)], [mine(1, 5)], 9)).a!.why).toBe('You have changed more of it in the meantime.');
  vi.unstubAllGlobals();
});

it('puts nothing online that its person wrote while the suggestion was on screen', async () => {
  vi.stubGlobal('fetch', () => { throw new Error('nothing to ask'); });
  const shown = doc({ status: 'kept', standing: live });
  const out = await publishDrafts([{ ...shown, others: [{ name: 'Ana', you: true, edits: 1, at: 1 }] }], [shown]);
  vi.unstubAllGlobals();
  expect(out.a!.online).toBe(false);
});

it('names what is online as soon as somebody keeps it, and how much changes', () => {
  const part = (kind: string) => ({ kind, name: '', before: null, after: null });
  const site = doc({ kind: 'site', atOnce: 'online', parts: [part('menu'), part('design'), part('design')], changes: 3 });
  const trash = doc({ atOnce: 'online', parts: [part('trash')] });
  expect(atOnce([site, trash, doc({})])).toEqual({ names: 'the menu and the design', count: 2, gone: 1 });
  expect(howMuch([doc({ changes: 12 })])).toBe('12 changes on 1 page.');
  expect(howMuch([doc({ changes: 12 }), site])).toBe('15 changes in 2 places.');
});

it('groups addresses by the site they lead to, each as a browser reads it', () => {
  const link = (url: string) => ({ what: 'link', url, of: 'a' }) as const;
  // The second letter is a Cyrillic one.
  const hosts = byHost([link('https://a.test/1'), link('https://p\u0430y.test/'), link('https://a.test/\u202e2'), link('mailto:ana@a.test')]);
  expect(hosts.map(({ name, leads }) => [name, leads.map(({ shown }) => shown)])).toEqual([
    ['a.test', ['https://a.test/1', 'https://a.test/%E2%80%AE2']],
    ['xn--py-7kc.test', ['https://xn--py-7kc.test/']],
    ['', ['mailto:ana@a.test']],
  ]);
});
