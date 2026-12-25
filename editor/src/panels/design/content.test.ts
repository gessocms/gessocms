import { describe, expect, it } from 'vitest';
import { fixturePage } from '../../api/fixtures';
import { findNode } from '../../state';
import { createStore } from '../../state/edits';
import '../../state';
import {
  applyAlt,
  applyEntries,
  applyDecoration,
  applyHref,
  applyLevel,
  applyRich,
  applyText,
  embedError,
  hrefError,
  isSafeHref,
  pageHref,
  loadAllPages,
  pagesFromList,
  selectedKind,
  startRich,
} from './content';

describe('href validation', () => {
  it('accepts the same schemes the server does', () => {
    expect(isSafeHref('/about')).toBe(true);
    expect(isSafeHref('/')).toBe(true);
    expect(isSafeHref('#section')).toBe(true);
    expect(isSafeHref('https://example.com')).toBe(true);
    expect(isSafeHref('http://example.com')).toBe(true);
    expect(isSafeHref('mailto:hi@example.com')).toBe(true);
    expect(isSafeHref('tel:+15551212')).toBe(true);
  });

  it('rejects javascript, protocol-relative, and quoted values', () => {
    expect(isSafeHref('javascript:alert(1)')).toBe(false);
    expect(isSafeHref('//evil.test')).toBe(false);
    expect(isSafeHref('/a b')).toBe(false);
    expect(isSafeHref('/a"b')).toBe(false);
    expect(isSafeHref('/\\evil')).toBe(false);
    expect(hrefError('')).toMatch(/URL/);
    expect(hrefError('javascript:alert(1)')).toMatch(/http/);
    expect(hrefError('/about')).toBeNull();
    expect(embedError('https://example.com/video')).toMatch(/cannot be embedded/);
    expect(embedError('https://youtu.be/dQw4w9WgXcQ')).toBeNull();
    expect(embedError(' ')).toBeNull();
  });

  it('maps a page slug to a site path', () => {
    expect(pageHref('')).toBe('/');
    expect(pageHref('about')).toBe('/about');
  });
});

describe('pagesFromList', () => {
  it('keeps only well-shaped rows', () => {
    expect(
      pagesFromList({
        pages: [
          { id: '1', site_id: 's', slug: 'about', title: 'About', updated_at: 1 },
          { id: 2 },
        ],
      }),
    ).toEqual([{ id: '1', title: 'About', slug: 'about' }]);
    expect(pagesFromList(null)).toEqual([]);
  });
});

describe('loadAllPages', () => {
  it('follows next_after until the last page', async () => {
    const batches: Record<string, unknown> = {
      '/api/editor/sites/site/pages': {
        pages: [
          { id: '1', title: 'A', slug: 'a' },
          { id: '2', title: 'B', slug: 'b' },
        ],
        next_after: 'b',
      },
      '/api/editor/sites/site/pages?after=b': {
        pages: [{ id: '3', title: 'C', slug: 'c' }],
        next_after: null,
      },
    };
    const urls: string[] = [];
    const got = await loadAllPages('site', async (url) => {
      urls.push(url);
      return batches[url];
    });
    expect(urls).toEqual([
      '/api/editor/sites/site/pages',
      '/api/editor/sites/site/pages?after=b',
    ]);
    expect(got.map((p) => p.id)).toEqual(['1', '2', '3']);
  });
});

describe('apply content through the undo stack', () => {
  it('sets heading level, href, alt and image as undoable patches', () => {
    const s = createStore();
    s.load(structuredClone(fixturePage));
    globalThis.__gesso!.store = s;
    const heading = 'hero-title';
    applyLevel(heading, 6);
    expect(findNode(s.getState().page!.root, heading)?.props).toMatchObject({ level: 6 });
    s.undo();
    expect(findNode(s.getState().page!.root, heading)?.props).toMatchObject({ level: 1 });

    s.apply([
      {
        op: 'insert',
        parent: 'hero',
        index: 3,
        node: { id: 'hero-img', kind: 'image', props: { src: `/media/${'a'.repeat(64)}.png`, alt: 'Door' }, children: [] },
      },
    ]);
    applyAlt('hero-img', 'A red door');
    expect(findNode(s.getState().page!.root, 'hero-img')?.props).toMatchObject({ alt: 'A red door' });
    s.undo();
    expect(findNode(s.getState().page!.root, 'hero-img')?.props).toMatchObject({ alt: 'Door' });
    applyDecoration('hero-img', true);
    expect(findNode(s.getState().page!.root, 'hero-img')?.props).toMatchObject({ alt: '', decorative: true });
    applyDecoration('hero-img', false);
    expect(findNode(s.getState().page!.root, 'hero-img')?.props).not.toHaveProperty('decorative');

    applyEntries('hero', ' opening  <hour> ');
    expect(findNode(s.getState().page!.root, 'hero')?.props).toMatchObject({ repeats: 'opening hour ' });
    applyEntries('hero', ' ');
    expect(findNode(s.getState().page!.root, 'hero')?.props).not.toHaveProperty('repeats');

    expect(applyHref('hero-cta', 'javascript:alert(1)')).not.toBeNull();
    expect(applyHref('hero-cta', '/about')).toBeNull();
    expect(findNode(s.getState().page!.root, 'hero-cta')?.props).toMatchObject({ href: '/about' });
    // A booking calendar with the address of a film is a film.
    s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'cal', kind: 'embed', props: { shows: 'booking' }, children: [] } as never }]);
    expect(applyHref('cal', 'https://calendly.com/maya/intro')).toBeNull();
    expect(findNode(s.getState().page!.root, 'cal')?.props).toMatchObject({ shows: 'booking' });
    applyHref('cal', 'https://youtu.be/dQw4w9WgXcQ');
    expect(findNode(s.getState().page!.root, 'cal')?.props).toMatchObject({ shows: 'film' });
    applyText('hero-cta', 'label', 'Go now');
    expect(findNode(s.getState().page!.root, 'hero-cta')?.props).toMatchObject({ label: 'Go now' });
  });

  it('turns plain text into formatted text that reads the same, in one step', () => {
    const s = createStore();
    s.load(structuredClone(fixturePage));
    globalThis.__gesso!.store = s;
    s.apply([
      { op: 'insert', parent: 'hero', index: 0, node: { id: 'words', kind: 'text', props: { text: 'a < b & "c"' }, children: [] } },
    ]);
    const words = () => findNode(s.getState().page!.root, 'words')!;
    startRich(words() as Parameters<typeof startRich>[0]);
    expect(words().props).toEqual({ text: 'a &lt; b &amp; "c"', rich: true });
    s.undo();
    expect(words().props).toEqual({ text: 'a < b & "c"' });
  });

  it('keeps formatted text whole, or keeps the last text that fits', () => {
    const s = createStore();
    s.load(structuredClone(fixturePage));
    globalThis.__gesso!.store = s;
    s.apply([
      { op: 'insert', parent: 'hero', index: 0, node: { id: 'words', kind: 'text', props: { text: 'a', rich: true }, children: [] } },
    ]);
    const text = () => findNode(s.getState().page!.root, 'words')!.props;
    expect(applyRich('words', '<ul><li>a</li></ul>')).toBeNull();
    expect(applyRich('words', `<p>${'é'.repeat(17000)}</p>`)).toMatch(/full/);
    expect(text()).toEqual({ text: '<ul><li>a</li></ul>', rich: true });
  });

  it('names the inspector kind for image, link, button and heading only', () => {
    expect(selectedKind({ id: 'h', kind: 'heading', props: { text: 'Hi', level: 2 }, children: [] })).toBe(
      'heading',
    );
    expect(selectedKind({ id: 's', kind: 'section', props: {}, children: [] })).toBeNull();
    expect(selectedKind(undefined)).toBeNull();
  });
});
