import { expect, it } from 'vitest';
import { withParts, type SharedPart } from '../parts/parts';
import type { Node } from '../state/types';
import { CAME, dyeText, dyeTree, END, WENT } from './dye';
import { dyeSides } from './sides';

const node = (id: string, kind: string, props: object, children: Node[] = [], style?: object) => ({ id, kind, props, children, ...(style && { style }) }) as unknown as Node;
const page = (...children: Node[]) => node('page', 'page', {}, children);
const text = (id: string, words: string, style?: object) => node(id, 'text', { text: words }, [], style);
/** `[new]` and `{gone}`. */
const plain = (words: unknown) => String(words).replaceAll(CAME, '[').replaceAll(WENT, '{').replace(/[\[{][^\uE002]*\uE002/g, (m) => m.slice(0, -1) + (m[0] === '[' ? ']' : '}'));
const words = (root: Node): string[] => [plain((root.props as { text?: string }).text ?? ''), ...root.children.flatMap(words)].filter(Boolean);

it('marks the words that came and crosses out those that went', () => {
  expect(plain(dyeText('Coffee costs €12 today', 'Coffee costs €14 today'))).toBe('Coffee costs {€12}[€14] today');
  expect(plain(dyeText('', 'New here'))).toBe('[New here]');
});

it('puts marks around words and never around tags', () => {
  const dyed = dyeText('<p>Bread and <b>butter</b></p>', '<p>Bread and <b>jam</b></p><p>Milk</p>');
  expect(plain(dyed)).toContain('<b>{butter}[jam]</b>');
  expect(plain(dyed)).toContain('<p>[Milk]</p>');
  expect(dyed.replace(/<[^>]*>/g, '').split(END).length - 1).toBe(3);
  for (const tag of dyed.match(/<[^>]*>/g) ?? []) expect(tag).not.toMatch(/[\uE000-\uE002]/);
});

it('does not leave half of a tag pair behind', () => {
  const dyed = plain(dyeText('<p>One</p><p>Two</p>', '<p>One</p>'));
  const count = (tag: string) => dyed.split(tag).length;
  expect(count('<p>')).toBe(count('</p>'));
  const split = plain(dyeText('<p>One two</p>', '<p>One</p><p>two</p>'));
  expect(split.split('<p>').length).toBe(split.split('</p>').length);
});

it('puts what is gone back where it stood', () => {
  const before = page(text('a', 'A'), text('b', 'B'), text('c', 'C'));
  const { root, changed } = dyeTree(before, page(text('a', 'A'), text('c', 'C'), text('d', 'D')));
  expect(changed).toBe(true);
  expect(words(root)).toEqual(['A', '{B}', 'C', '[D]']);
  expect(words(dyeTree(before, page(text('b', 'B'), text('c', 'C'))).root)).toEqual(['{A}', 'B', 'C']);
});

it('takes a section that is gone with everything in it, but not what moved out', () => {
  const before = page(node('s', 'section', {}, [text('x', 'X'), text('y', 'Y')]), text('z', 'Z'));
  const { root } = dyeTree(before, page(text('z', 'Z'), text('y', 'Y')));
  expect(words(root).sort()).toEqual(['Y', 'Z', '{X}']);
  const ids: string[] = [];
  (function visit(n: Node) { ids.push(n.id); n.children.forEach(visit); })(root);
  expect(new Set(ids).size).toBe(ids.length);
});

it('points out what changed in another way than its words, and nothing where nothing did', () => {
  const same = page(text('a', 'A'));
  expect(dyeTree(same, structuredClone(same))).toMatchObject({ marks: [], changed: false });
  expect(dyeTree(page(text('a', 'A')), page(text('a', 'A', { color: 'red' }))).marks).toEqual(['a']);
  expect(dyeTree(page(text('a', 'A')), page(text('a', 'B', { color: 'red' }))).marks).toEqual(['a']);
  expect(dyeTree(page(text('a', 'A')), page(text('a', 'B'))).marks).toEqual([]);
});

it('marks what a page says itself in a shared part, and only that', () => {
  const part = { blocks: [text('t', 'Call us'), node('b', 'button', { label: 'Call', href: '/call' })] } as unknown as SharedPart;
  const use = (own: object) => withParts(page(node('one', 'part', { part: 'call', own })), { call: part });
  expect(dyeTree(use({ t: { text: 'Call' } }), use({ t: { text: 'Call' } }))).toMatchObject({ marks: [], changed: false });
  const { root, marks } = dyeTree(use({}), use({ t: { text: 'Call Ana' }, b: { href: '/ana' } }));
  expect(words(root)).toEqual(['Call {us}[Ana]']);
  expect(marks).toEqual(['one.b']);
});

it('marks on each side what the other one does not have', () => {
  const before = page(text('a', 'Costs €12 today'), text('b', 'Gone'), text('c', 'Same'), text('d', 'Big', { color: 'red' }));
  const [was, now] = dyeSides(before, page(text('a', 'Costs €14 today'), text('c', 'Same'), text('n', 'New'), text('d', 'Big', { color: 'blue' })));
  expect(words(was.root)).toEqual(['Costs {€12} today', '{Gone}', 'Same', 'Big']);
  expect(words(now.root)).toEqual(['Costs [€14] today', 'Same', '[New]', 'Big']);
  expect([was.marks, now.marks]).toEqual([['b', 'd'], ['n', 'd']]);
});

it('opens what folds out where something in it differs, and only there', () => {
  const tab = (id: string, words: string) => node(id, 'accordion', { text: id }, [text(id + '1', words)]);
  const tabs = (one: string, two: string) => page(node('tabs', 'tabs', {}, [tab('a', one), tab('b', two), tab('c', 'Same')]), node('q', 'accordion', { text: 'q' }, [text('q1', 'Same')]));
  const open = (root: Node): string[] => [...((root.props as { open?: boolean }).open ? [root.id] : []), ...root.children.flatMap(open)];
  const [was, one, two] = [tabs('x', 'y'), tabs('x', 'z'), tabs('w', 'z')];
  expect(open(dyeTree(was, one).root)).toEqual(['b']);
  expect(dyeTree(was, one).root.children[0]!.kind).toBe('tabs');
  // Next to each other, only one of them could be read.
  expect(open(dyeTree(was, two).root)).toEqual(['a', 'b']);
  expect(dyeTree(was, two).root.children[0]!.kind).toBe('container');
  expect(dyeSides(was, two).map(({ root }) => open(root))).toEqual([['a', 'b'], ['a', 'b']]);
});
