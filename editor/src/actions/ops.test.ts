// @vitest-environment jsdom
import { expect, it } from 'vitest';
import { applyPatch } from '../state/patch';
import type { Node } from '../state/types';
import { bareOps, chosen, copyOps, mayTurn, mayUnwrap, mayWrap, reachOut, readWorn, removeOps, shiftOps, turnOps, unwrapOps, wearAll, wornBy, wrapOps } from './ops';

const node = (id: string, kind: string, props: object = {}, children: Node[] = [], style: object = {}) => ({ id, kind, props, style, children }) as unknown as Node;
const page = () => node('root', 'page', {}, [
  node('s', 'section', {}, [
    node('a', 'heading', { text: 'One & only', level: 2 }, [], { color: '#111111', 'mobile:font-size': '20px' }),
    node('b', 'text', { text: '<p>Bold <b>words</b></p><p>and more</p>', rich: true }),
    node('c', 'button', { label: 'Go', href: '/go' }, [], { padding: '4px' }),
    node('row', 'container', {}, [node('x', 'text', { text: 'x' }), node('y', 'text', { text: 'y' })], { display: 'flex', gap: '8px', color: 'red' }),
  ]),
  node('t', 'section', {}, [node('z', 'text', { text: 'z' })]),
]);
const shape = (at: Node): unknown => (at.children.length ? { [at.id]: at.children.map(shape) } : at.id);
const find = (at: Node, id: string): Node | undefined => (at.id === id ? at : at.children.map((child) => find(child, id)).find(Boolean));

it('takes what is chosen from top to bottom, and nothing twice', () => {
  expect(chosen(page(), ['y', 'row', 'a', 'root', null]).map((at) => at.node.id)).toEqual(['a', 'row']);
});

it('removes several, and goes on with the next that stays', () => {
  const root = page();
  const { patch, next } = removeOps(chosen(root, ['a', 'c']));
  expect(shape(applyPatch(root, patch))).toEqual({ root: [{ s: ['b', { row: ['x', 'y'] }] }, { t: ['z'] }] });
  expect(next).toBe('row');
  expect(removeOps(chosen(root, ['x', 'y'])).next).toBe('row');
  expect(removeOps(chosen(root, ['s', 't'])).next).toBeNull();
});

it('puts copies after the last one, in their order', () => {
  const root = page();
  const { patch, made } = copyOps(chosen(root, ['a', 'c']), (each) => ({ ...each, id: each.id + '2' }));
  expect(made).toEqual(['a2', 'c2']);
  expect(shape(applyPatch(root, patch))).toEqual({ root: [{ s: ['a', 'b', 'c', 'a2', 'c2', { row: ['x', 'y'] }] }, { t: ['z'] }] });
});

it('moves several by one place, together or not at all', () => {
  const root = page();
  expect((applyPatch(root, shiftOps(chosen(root, ['a', 'b']), 'down')).children[0]!.children.map(({ id }) => id))).toEqual(['c', 'a', 'b', 'row']);
  expect((applyPatch(root, shiftOps(chosen(root, ['b', 'c']), 'up')).children[0]!.children.map(({ id }) => id))).toEqual(['b', 'c', 'a', 'row']);
  expect(shiftOps(chosen(root, ['a', 'b']), 'up')).toEqual([]);
  expect(shiftOps(chosen(root, ['a', 'x']), 'down')).toEqual([]);
});

it('puts a container around blocks and takes it away again', () => {
  const root = page();
  const places = chosen(root, ['a', 'c']);
  expect(mayWrap(places)).toBe(true);
  expect(mayWrap(chosen(root, ['a', 'z']))).toBe(false);
  expect(mayWrap(chosen(root, ['s']))).toBe(false);
  const wrapped = applyPatch(root, wrapOps(places, 'box'));
  expect(shape(wrapped)).toEqual({ root: [{ s: [{ box: ['a', 'c'] }, 'b', { row: ['x', 'y'] }] }, { t: ['z'] }] });
  const [box] = chosen(wrapped, ['box']);
  expect(mayUnwrap(box!)).toBe(true);
  expect(shape(applyPatch(wrapped, unwrapOps(box!)))).toEqual({ root: [{ s: ['a', 'c', 'b', { row: ['x', 'y'] }] }, { t: ['z'] }] });
  // Two blocks of a row stay beside each other in it.
  expect(find(applyPatch(root, wrapOps(chosen(root, ['x', 'y']), 'in')), 'in')!.style).toEqual({ display: 'flex', gap: '8px' });
});

it('turns a block into another with the same words, look and place', () => {
  const root = page();
  const to = (id: string, kind: Parameters<typeof turnOps>[1]) => find(applyPatch(root, turnOps(chosen(root, [id])[0]!, kind)), id)!;
  expect(to('a', 'heading3').props).toEqual({ text: 'One & only', level: 3 });
  expect(to('a', 'text')).toMatchObject({ kind: 'text', props: { text: 'One & only' }, style: { color: '#111111' } });
  expect(to('b', 'heading1').props).toEqual({ text: 'Bold words and more', level: 1 });
  expect(to('c', 'link').props).toMatchObject({ href: '/go' });
  expect(shape(applyPatch(root, turnOps(chosen(root, ['b'])[0]!, 'button')))).toEqual(shape(root));
  expect(mayTurn(node('i', 'image'))).toBe(false);
  expect(mayTurn({ ...node('i', 'text'), binding: { field: 'title' } } as Node)).toBe(false);
});

it('gives a block the look of another, without what holds a box together', () => {
  const root = page();
  const worn = readWorn(JSON.stringify(wornBy(find(root, 'row')!)))!;
  const text = applyPatch(root, wearAll(find(root, 'a')!, worn));
  expect(find(text, 'a')!.style).toEqual({ color: 'red' });
  const box = applyPatch(root, wearAll(find(root, 's')!, worn));
  expect(find(box, 's')!.style).toEqual({ display: 'flex', gap: '8px', color: 'red' });
  expect(find(applyPatch(root, bareOps(find(root, 'a')!)), 'a')!.style ?? {}).toEqual({});
  expect(wearAll(find(root, 'row')!, worn)).toEqual([]);
});

it('takes block styles, dark colors and states along, where the other block can have them', () => {
  const link = { ...node('l', 'link'), props: { text: 'Go', href: '/', classes: 'card' }, style: { 'dark:color': '#eee', 'mobile:active:color': 'red', 'hover:opacity': '0.5', 'tablet:z-index': '3', 'background-image': 'conic-gradient(red, blue)' } } as unknown as Node;
  const worn = readWorn(JSON.stringify(wornBy(link)))!;
  const root = { id: 'p', kind: 'page', props: {}, children: [{ ...node('t', 'text'), props: { text: 'Hi' } }] } as unknown as Node;
  const text = find(applyPatch(root, wearAll(find(root, 't')!, worn)), 't')!;
  expect(text.props).toMatchObject({ classes: 'card' });
  expect(text.style).toEqual({ 'dark:color': '#eee', 'hover:opacity': '0.5', 'background-image': 'conic-gradient(red, blue)' });
  expect(find(applyPatch({ ...root, children: [text] } as Node, bareOps(text)), 't')!.props).not.toHaveProperty('classes');
  // What a link has while it is pressed goes when it becomes a text.
  const turned = find(applyPatch({ ...root, children: [link] } as Node, turnOps(chosen({ ...root, children: [link] } as Node, ['l'])[0]!, 'text')), 'l')!;
  expect(turned.props).toMatchObject({ classes: 'card' });
  expect(turned.style).not.toHaveProperty('mobile:active:color');
});

it('reads only styles that a page may have', () => {
  expect(readWorn('{"kind":"text","style":{"color":"red","background":"url(javascript:1)","nonsense":"1"}}')).toEqual({ kind: 'text', style: { color: 'red' } });
  for (const bad of [null, '', '{', '{"kind":1,"style":{}}', '{"kind":"text"}']) expect(readWorn(bad)).toBeNull();
});

it('takes the next one as well, and gives it back', () => {
  const root = page();
  let ids = ['b'];
  ids = reachOut(root, ids, 'down');
  expect(ids).toEqual(['b', 'c']);
  ids = reachOut(root, ids, 'down');
  expect(ids).toEqual(['b', 'c', 'row']);
  ids = reachOut(root, ids, 'up');
  expect(ids).toEqual(['b', 'c']);
  ids = reachOut(root, reachOut(root, ids, 'up'), 'up');
  expect(ids).toEqual(['b', 'a']);
  expect(reachOut(root, ids, 'up')).toEqual(['b', 'a']);
});
