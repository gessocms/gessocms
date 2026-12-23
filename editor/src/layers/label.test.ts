import { describe, expect, it } from 'vitest';
import type { Node } from '../state';
import { extraText, nodeLabel } from './label';

const heading = (text: string): Node => ({
  id: 'n',
  kind: 'heading',
  props: { text, level: 1 },
  children: [],
});

describe('extraText', () => {
  it('uses text, label, or alt from the matching kind, trimmed', () => {
    expect(extraText(heading('  Hello  '))).toBe('Hello');
    expect(extraText({ id: 'n', kind: 'button', props: { label: 'Go', href: '/' }, children: [] })).toBe('Go');
    expect(extraText({ id: 'n', kind: 'image', props: { alt: 'Photo' }, children: [] })).toBe('Photo');
    expect(extraText({ id: 'n', kind: 'link', props: { text: 'Home', href: '/' }, children: [] })).toBe('Home');
  });

  it('cuts long copy to 80 characters', () => {
    const text = 'a'.repeat(120);
    expect(extraText({ id: 'n', kind: 'text', props: { text }, children: [] })).toBe('a'.repeat(80));
  });

  it('strips markup tags from rich copy', () => {
    expect(extraText(heading('<b>Hello</b> world'))).toBe('Hello world');
    expect(extraText({ id: 'n', kind: 'text', props: { text: '<a href="/x">Go</a>' }, children: [] })).toBe('Go');
  });

  it('parts words between blocks and lines, not inside them', () => {
    const copy = '<h2>One</h2><p>H<sub>2</sub>O, <strong>two</strong>, <a href="/x">three</a><br>four</p>';
    expect(extraText({ id: 'n', kind: 'text', props: { text: copy, rich: true }, children: [] })).toBe('One H2O, two, three four');
  });

  it('reads the signs of formatted copy, and leaves plain copy as typed', () => {
    const copy = '<p>Fish &amp; chips &lt;3</p>';
    expect(extraText({ id: 'n', kind: 'text', props: { text: copy, rich: true }, children: [] })).toBe('Fish & chips <3');
    expect(extraText(heading('Type &amp; here'))).toBe('Type &amp; here');
  });

  it('names the field a block shows, unless it has words of its own', () => {
    const bound = (kind: Node['kind'], binding: Node['binding'], props = {}) => ({ id: 'n', kind, props, binding, children: [] }) as Node;
    expect(extraText(bound('text', { collection: 'posts', field: 'author.job_title' }))).toBe('{author job title}');
    expect(extraText(bound('image', { collection: 'posts', props: { src: 'cover' } }))).toBe('{cover}');
    expect(extraText(bound('link', { collection: 'posts', props: { href: '$url' } }, { text: 'Read more' }))).toBe('Read more');
    expect(extraText(bound('collection-list', { collection: 'posts' }))).toBe('posts');
    expect(extraText(bound('collection-list', undefined))).toBe('');
  });

  it('ignores inherited props', () => {
    const props = Object.assign(Object.create({ text: 'inherited' }), { level: 1 as const });
    expect(extraText({ id: 'n', kind: 'heading', props, children: [] })).toBe('');
  });
});

describe('nodeLabel', () => {
  it('joins kind and extra text', () => {
    expect(nodeLabel(heading('Title'))).toBe('heading · Title');
    expect(nodeLabel({ id: 'n', kind: 'section', props: { padding: 0 }, children: [] })).toBe('section');
  });
});
