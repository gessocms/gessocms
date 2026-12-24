import { describe, expect, it } from 'vitest';
import type { Bound } from '../../canvas/bound';
import { applyPatch } from '../../state/patch';
import type { Binding, Node } from '../../state/types';
import { bindPart, describeSource, formatsFor, partSource, sameSource, sampleTree, shownAt, sourcesFor, unbindPart, type Part } from './bind';
import { people, posts, tags } from './fixtures';

const all = [posts, people, tags];
const node = (kind: Node['kind'], props: object = {}, binding?: Binding, children: Node[] = []) =>
  ({ id: 'n', kind, props, children, ...(binding && { binding }) }) as Node;
const run = (n: Node, ops: ReturnType<typeof bindPart>) => applyPatch({ id: 'root', kind: 'page', props: {}, children: [n] }, ops).children[0];
const offered = (part: Part, kind: Node['kind'], scope = { collection: posts, listed: true } as Parameters<typeof sourcesFor>[2]) =>
  sourcesFor(part, kind, scope, all).map((g) => [g.name, g.sources.map((s) => s.source)]);

describe('what a block is offered', () => {
  it('fits the part, with references and what every item has', () => {
    expect(offered('text', 'text')).toEqual([
      ['Post', ['$title', 'body', 'summary', 'day', 'author', 'tags', 'views']],
      ['author', ['author.site']],
      ['Every post', ['$author', '$published_at', '$updated_at', '$url', '$index']],
    ]);
    expect(offered('text', 'heading')[0][1]).not.toContain('body');
    expect(offered('image', 'image')).toEqual([['Post', ['cover', 'photos']], ['author', ['author.photo', 'author.site']]]);
    expect(offered('href', 'link')[0][1]).toEqual(['$url', 'cover', 'summary', 'author']);
  });

  it('starts with the values of the row in a list over one field', () => {
    const row = posts.fields.find((f) => f.key === 'steps')!;
    expect(offered('text', 'text', { collection: posts, listed: true, row })[0]).toEqual(['Each of “steps”', ['steps.what']]);
  });

  it('has names for what is chosen, and none for a field that is gone', () => {
    const name = (source: string) => describeSource(source, posts, all)?.name;
    expect(['$title', 'author.site', 'author.$title', 'steps.what', 'gone', 'author.gone'].map(name)).toEqual([
      'title', 'author: site', 'author: title', 'steps: what', undefined, undefined,
    ]);
    expect(sameSource(posts, 'title', '$title')).toBe(true);
    expect(sameSource(posts, 'summary', '$title')).toBe(false);
    expect(sameSource(posts, undefined, '$title')).toBe(false);
  });
});

describe('connecting', () => {
  it('writes dates for people and for machines', () => {
    const made = run(node('text', { text: 'x' }), bindPart(node('text'), 'text', 'posts', { source: 'day', type: 'date' }));
    expect(made.binding).toEqual({ collection: 'posts', field: 'day', props: { datetime: 'day' } });
    expect(made.props).toMatchObject({ format: 'date:long' });
    const words = run(made, bindPart(made, 'text', 'posts', { source: 'summary', type: 'text' }));
    expect(words.binding).toEqual({ collection: 'posts', field: 'summary' });
    expect(words.props).not.toHaveProperty('format');
  });

  it('keeps the other part, and has one name for the address', () => {
    const link = node('link', { text: 'More' }, { collection: 'posts', field: '$title', href: 'summary' });
    const made = run(link, bindPart(link, 'href', 'posts', { source: '$url', type: 'address' }));
    expect(made.binding).toEqual({ collection: 'posts', field: '$title', props: { href: '$url' } });
    // One binding reads one collection.
    expect(run(made, bindPart(made, 'text', 'people', { source: '$title', type: 'text' })).binding).toEqual({ collection: 'people', field: '$title' });
  });

  it('takes an image that an older page bound by its field', () => {
    const image = node('image', {}, { collection: 'posts', field: 'cover', props: { alt: '$title' } });
    expect(partSource(image, 'image')).toBe('cover');
    const made = run(image, bindPart(image, 'image', 'posts', { source: 'photos', type: 'gallery' }));
    expect(made.binding).toEqual({ collection: 'posts', props: { alt: '$title', src: 'photos' } });
  });

  it('offers formats for dates and numbers alone', () => {
    expect([formatsFor('date').length, formatsFor('number').length, formatsFor('text').length]).toEqual([3, 2, 0]);
  });
});

describe('disconnecting', () => {
  const bound: Binding = { collection: 'posts', field: '$title' };

  it('keeps the words, plain or formatted', () => {
    const heading = node('heading', { text: '', level: 2 }, bound);
    expect(run(heading, unbindPart(heading, 'text', { hidden: false, text: 'Tea & <milk>' }))).toMatchObject({ binding: undefined, props: { text: 'Tea & <milk>' } });
    const text = node('text', { text: '' }, bound);
    expect(run(text, unbindPart(text, 'text', { hidden: false, rich: true, text: '<p>One</p>' })).props).toEqual({ text: '<p>One</p>', rich: true });
    expect(run(text, unbindPart(text, 'text', { hidden: false, lines: true, text: 'a < b\nc' })).props).toEqual({ text: 'a &lt; b<br>c', rich: true });
  });

  it('keeps as words what is too long to be formatted in a block', () => {
    const text = node('text', { text: '', rich: true }, bound);
    const made = run(text, unbindPart(text, 'text', { hidden: false, rich: true, text: '<p>word</p>'.repeat(5000) }));
    expect(made.props).not.toHaveProperty('rich');
    expect((made.props as { text: string }).text).toMatch(/^word word /);
  });

  it('keeps the address, the image and the other part', () => {
    const link = node('button', { label: 'Go' }, { ...bound, props: { href: '$url' } });
    const made = run(link, unbindPart(link, 'href', { hidden: false, text: 'x', href: '/blog/tea/' }));
    expect(made).toMatchObject({ binding: bound, props: { href: '/blog/tea/' } });
    const image = node('image', {}, { collection: 'posts', props: { src: 'cover' } });
    expect(run(image, unbindPart(image, 'image', { hidden: false, image: { src: '/media/a', alt: 'A' } }))).toMatchObject({ props: { src: '/media/a', alt: 'A' } });
  });

  it('changes nothing else when there is no value', () => {
    const text = node('text', { text: 'Own' }, { ...bound, props: { datetime: 'day' } });
    expect(run(text, unbindPart(text, 'text', undefined))).toMatchObject({ binding: undefined, props: { text: 'Own' } });
  });
});

describe('values on the canvas', () => {
  const inner = { ...node('text', { text: '' }, { collection: 'posts', field: 'summary' }), id: 'line' } as Node;
  const list = { ...node('collection-list', {}, { collection: 'posts', list: { limit: 9, per_page: 3 } }, [inner]), id: 'list' } as Node;
  const root = { id: 'root', kind: 'page', props: {}, children: [list] } as Node;

  it('are those of the first item that has one', () => {
    const values: Bound = {
      item: null, problems: {},
      nodes: { list: { items: [], total: 2, rows: [{ line: { hidden: true } }, { line: { hidden: false, text: 'Second' } }] } },
    };
    expect(shownAt(values, root, 'line')?.text).toBe('Second');
    expect(shownAt(null, root, 'line')).toBeUndefined();
  });

  it('are asked for in the same list, for one item', () => {
    const tree = sampleTree({ root }, inner, 'text', [{ collection: 'posts', sources: [{ source: 'day', name: 'Day', type: 'date' }] }]);
    expect(tree.children[0]).toMatchObject({ id: 'list', binding: { list: { limit: 1 } }, children: [{ id: 'posts:day', binding: { field: 'day' }, props: { format: 'date:long' } }] });
    expect(JSON.stringify(tree)).not.toContain('per_page');
  });
});
