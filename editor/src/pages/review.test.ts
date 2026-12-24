import { expect, it } from 'vitest';
import { effect, inspectPage } from './Review';
import type { Snapshot } from './Metadata';
import type { Node } from '../state/types';
import { leftovers } from './leftovers';
import cases from './pageChecks.json';

const doc: Snapshot = {
  revision: 'a',
  url: 'https://example.test/',
  public_url: true,
  title: 'Home',
  metadata: {
    title: '',
    description: 'A short introduction.',
    canonical: '',
    social_title: '',
    social_description: '',
    social_image: '',
    redirects: [],
    noindex: false,
  },
};
const heading: Node = { kind: 'heading', props: { level: 1, text: 'Welcome' }, id: 'h', children: [] };
const page: Node = { kind: 'page', id: 'home', props: {}, children: [heading] };

it('falls back to the page title while checking the live draft tree', () => {
  expect(inspectPage(page, doc).filter(([, warning]) => warning)).toEqual([]);
});

it('says how many files visitors will not get', () => {
  const targets = { current: '', published: [], drafts: [], redirects: [] };
  const deleted = (missingImages: number) =>
    inspectPage(page, doc, { ...targets, missingImages }).filter(([label]) => label === 'Deleted files');
  expect(deleted(0)).toEqual([]);
  expect(deleted(1)[0][1]).toMatch(/^1 file was deleted .* will not be published\./);
  expect(deleted(2)[0][1]).toMatch(/^2 files were deleted/);
});

it('asks an item template only for what its items do not bring', () => {
  const bound = (kind: 'image' | 'link', props: object) =>
    ({ kind, id: kind, props: {}, binding: { collection: 'posts', props }, children: [] }) as unknown as Node;
  const root: Node = { ...page, children: [heading, bound('image', { src: 'cover' }), bound('link', { href: '$url' })] };
  const empty = { ...doc, metadata: { ...doc.metadata, title: '', description: '' }, title: '' };
  const rows = inspectPage(root, empty, undefined, [], true);
  expect(rows.map(([label]) => label)).toEqual(['Main heading', 'Images', 'Links and buttons']);
  expect(rows.filter(([label, warning]) => warning && label !== 'Links and buttons')).toEqual([]);
  expect(rows[2]![1]).not.toContain('missing or set to #');
});

it('finds indexing, content, image and link issues in nested sections', () => {
  const root: Node = {
    ...page,
    children: [
      {
        kind: 'section',
        id: 's',
        props: {},
        children: [
          heading,
          { ...heading, id: 'h2' },
          { kind: 'image', id: 'i', props: { src: '/photo.png' }, children: [] },
          { kind: 'button', id: 'b', props: { href: '#', label: 'Go' }, children: [] },
        ],
      },
    ],
  };
  const checks = inspectPage(root, {
    ...doc,
    metadata: { ...doc.metadata, title: 'a'.repeat(61), description: ' ', noindex: true },
  });
  expect(checks.filter(([, warning]) => warning)).toHaveLength(6);
  expect(checks.flat().join(' ')).toContain('alt text');
});

it('checks page destinations while ignoring other URLs', () => {
  const hrefs = [
    '/?ref=home',
    '/current/#heading',
    '/live?ref=link',
    '/old',
    '/draft/#heading',
    '/lost?ref=link',
    '/lost/',
    '/docs/setup/',
    '/docs/lost',
    '/media/01JABCDEF',
    '/assets/logo.svg',
    '/robots.txt',
    '//example.org/external',
    'https://example.org/external',
    'mailto:name@example.org',
    '#heading',
    'relative',
  ];
  const root: Node = {
    ...page,
    children: [
      heading,
      ...hrefs.map(
        (href): Node => ({ kind: 'button', props: { href, label: href }, id: href, children: [] }),
      ),
    ],
  };
  const targets = { current: 'current', published: ['', 'live', 'docs/setup'], drafts: ['draft'], redirects: ['old'], items: {} };
  expect(inspectPage(root, doc, targets).filter(([, warning]) => warning)).toEqual([
    [
      'Links and buttons',
      'Fix links to missing pages (/lost, /docs/lost). Publish these draft destinations or update their links (/draft).',
    ],
  ]);
  expect(inspectPage(root, doc).filter(([, warning]) => warning)).toEqual([]);
  // A draft that can go out in the same step needs no warning.
  const offer = { id: 'd', title: 'Draft', kind: 'page' as const, path: '/draft/', suggested: true, ready: true, findings: [] };
  const list = { code: 'list_drafts', level: 'warn', title: 'Posts', message: 'Nothing of “Posts” is on the site yet.' };
  expect(inspectPage(root, doc, targets, [list], false, [offer]).filter(([, warning]) => warning)).toEqual([
    ['Links and buttons', 'Fix links to missing pages (/lost, /docs/lost).'],
  ]);
  expect(inspectPage(root, doc, targets, [list]).some(([label]) => label === 'Posts')).toBe(true);
});

it('names the old addresses that a host does not forward', () => {
  const targets = {
    current: null,
    published: [],
    drafts: [],
    redirects: [],
    unsupported: [{ host: 's3', sources: ['/?p=12', '/a.php', '/b.php', '/c.php', '/d.php', '/e.php'] }],
  };
  expect(inspectPage(page, doc, targets).find(([label]) => label === 'Old addresses')?.[1]).toBe(
    'Not forwarded on S3 or R2: /?p=12, /a.php, /b.php, /c.php, /d.php and 1 more. Links to them find no page there.',
  );
});

it('warns when the destination lookup fails', () => {
  expect(inspectPage(page, doc, null)).toContainEqual([
    'Links and buttons',
    'Could not verify internal link destinations.',
  ]);
});

it('points out embeds that have no link yet', () => {
  const embed = (id: string, href?: string): Node => ({ kind: 'embed', id, props: { href }, children: [] });
  const root: Node = { ...page, children: [heading, embed('e1'), embed('e2', 'https://vimeo.com/76979871')] };
  expect(inspectPage(root, doc).find(([label]) => label === 'Embeds')?.[1]).toContain('1 embed has no link yet');
  expect(inspectPage(page, doc).some(([label]) => label === 'Embeds')).toBe(false);
});

it('points out embeds that visitors will not see', () => {
  const embed = (id: string, href: string): Node => ({ kind: 'embed', id, props: { href }, children: [] });
  const checks = (...hrefs: string[]) =>
    inspectPage({ ...page, children: [heading, ...hrefs.map((href) => embed(href, href))] }, doc)
      .find(([label]) => label === 'Embeds')?.[1];
  expect(checks('https://example.com/video')).toContain('1 embed has a link that cannot be shown');
  expect(checks('https://example.com/video', 'https://example.com/other')).toContain('2 embeds have links');
  expect(checks('https://vimeo.com/76979871')).toBeUndefined();
});

it('leaves what a collection fills in to its items', () => {
  const filled: Node = {
    kind: 'collection-list', id: 'l', props: {}, binding: { collection: 'posts' }, children: [
      { kind: 'image', id: 'i', props: {}, binding: { collection: 'posts', field: 'cover' }, children: [] },
      { kind: 'button', id: 'b', props: { label: 'Read' }, binding: { collection: 'posts', href: 'link' }, children: [] },
    ],
  };
  const root: Node = { ...page, children: [heading, filled] };
  const targets = { current: '', published: [], drafts: [], redirects: [] };
  expect(inspectPage(root, doc, targets).filter(([, warning]) => warning)).toEqual([]);
  expect(inspectPage({ ...page, children: [heading, { ...filled.children[0], binding: undefined }] }, doc)
    .find(([label]) => label === 'Images')?.[1]).toBe('1 image needs a source.');
});

it('adds what the server found on the finished page', () => {
  const targets = { current: '', published: [], drafts: ['plan'], redirects: [] };
  const root: Node = {
    ...page,
    children: [heading, { kind: 'button', id: 'b', props: { href: '/gone', label: 'Go' }, children: [] }],
  };
  const about = { level: 'warn', title: 'Links and buttons', message: '' };
  const found = [
    { ...about, code: 'link_missing', links: ['/gone/', '/blog/old/'] },
    { ...about, code: 'link_draft', links: ['/plan/'] },
    { ...about, code: 'list_cut', title: 'Lists', message: 'The list of “Posts” shows 1000 of 1200 items.' },
    { ...about, code: 'site_links', title: 'Site menu', message: 'It links to missing pages (/x/).', links: ['/x/'] },
  ];
  expect(inspectPage(root, doc, targets, found).filter(([, warning]) => warning)).toEqual([
    [
      'Links and buttons',
      'Fix links to missing pages (/gone, /blog/old). Publish these draft destinations or update their links (/plan).',
    ],
    ['Lists', 'The list of “Posts” shows 1000 of 1200 items.'],
    ['Site menu', 'It links to missing pages (/x/).', 'Navigation'],
  ]);
});

it('takes a connected title for the main heading', () => {
  const title: Node = {
    ...heading,
    props: { level: 1, text: '' },
    binding: { collection: 'posts', field: '$title' },
  };
  const root = { ...page, children: [title] };
  expect(inspectPage(root, doc).find(([label]) => label === 'Main heading')?.[1]).toBe('');
});

// The server says it about a draft that goes out with another one: `written` in publish/draft/along.rs.
it.each(cases)('says the same as the server: $name', ({ title, metadata, root, rows, template }) => {
  const said = [
    ...inspectPage(root as Node, { ...doc, title, metadata: { ...doc.metadata, ...metadata } }, undefined, [], template),
    ...leftovers(root as Node, null).filter(([label]) => label === 'Sample addresses'),
  ];
  expect(said.filter(([, warning]) => warning)).toEqual(rows);
});

it('says what else goes online', () => {
  expect(effect(false, 0)).toBe('Publishing replaces what visitors see on this page. Other pages stay as they are.');
  expect(effect(false, 1)).toBe('Publishing replaces what visitors see on this page. This also puts 1 draft online.');
  expect(effect(false, 10)).toMatch(/This also puts 10 drafts online\.$/);
  expect(effect(true, 2)).toMatch(/uses this template\. This also puts 2 drafts online\.$/);
});
