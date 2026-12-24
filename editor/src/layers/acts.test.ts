import { expect, it } from 'vitest';
import type { Node } from '../state/types';
import { againOp, calledIn, entryOf, firstWords, mayRemove, mayRepeat, placeOf, repeats } from './acts';
import { repeating } from './repeating';

const node = (id: string, kind: string, props: object = {}, children: Node[] = [], style = {}) => ({ id, kind, props, style, children }) as unknown as Node;
const card = (n: number, amount: string) =>
  node(`card${n}`, 'container', {}, [
    node(`name${n}`, 'heading', { text: `Card ${n}`, level: 3 }),
    node(`cost${n}`, 'container', {}, [node(`amount${n}`, 'text', { text: amount }, [], { 'font-size': '34px' }), node(`per${n}`, 'text', { text: 'a month' }, [], { 'font-size': '13px' })]),
  ], { padding: '24px' });
const page = node('page', 'page', {}, [
  node('prices', 'section', {}, [node('title', 'heading', { text: 'Prices', level: 2 }), node('plans', 'container', { repeats: 'price' }, [card(1, 'Free'), card(2, '$8')])]),
  node('end', 'section', {}, [node('mark', 'container', {}, [], { height: '9px' })]),
]);
const at = (id: string) => placeOf(page, id)!;

it('copies the entry of the marked box, whatever in it was chosen', () => {
  expect(repeats(at('plans').node)).toBe('price');
  expect(entryOf(page, 'amount2')!.node.id).toBe('card2');
  const op = againOp(entryOf(page, 'amount2')!);
  expect([op.parent, op.index, op.node.children.map(({ kind }) => kind)]).toEqual(['plans', 2, ['heading', 'container']]);
  expect(entryOf(page, 'title')).toBeUndefined();
  expect(repeating(page, 'amount2')).toBe(entryOf(page, 'amount2')!.parent);
  expect(repeating(page, 'title')).toBeUndefined();
});

it('offers one more only of an entry, or of what has a like neighbour', () => {
  expect(['card1', 'amount2', 'per2', 'title', 'prices'].map((id) => mayRepeat(at(id)))).toEqual([true, false, false, false, false]);
});

it('lets a writer remove words, whole sections and one of several, and not the design', () => {
  expect(['title', 'prices', 'card2', 'mark', 'cost1', 'plans'].map((id) => mayRemove(at(id), false))).toEqual([true, true, true, false, false, false]);
  expect(mayRemove(at('mark'), true)).toBe(true);
});

it('starts writing at the first words that are not those of a post', () => {
  expect(firstWords(at('plans').node)!.id).toBe('name1');
  const bound = { ...node('field', 'text'), binding: { collection: 'posts', props: {} } } as unknown as Node;
  expect(firstWords(node('box', 'container', {}, [bound, node('own', 'text')]))!.id).toBe('own');
  expect(firstWords(node('mark', 'container'))).toBeUndefined();
});

it('calls an entry what people call it, and everything else by its kind', () => {
  expect(['card1', 'title'].map((id) => calledIn(at(id)))).toEqual(['Price', 'Heading']);
});
