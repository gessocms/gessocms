import { expect, it } from 'vitest';
import type { Node } from '../state/types';
import { sections } from './sections';

let count = 0;
const box = (kind: 'section' | 'container', ...children: Node[]): Node => ({ id: `n${++count}`, kind, props: {}, children });
const page = (...children: Node[]): Node => ({ id: 'p', kind: 'page', props: {}, children });
const text = (text: string): Node => ({ id: `n${++count}`, kind: 'text', props: { text }, children: [] });
const heading = (text: string): Node => ({ id: `n${++count}`, kind: 'heading', props: { text, level: 2 }, children: [] });
const names = (root: Node) => sections(root).map((part) => part.name);

it('offers the sections of a page by their first heading, and not each block', () => {
  const hero = box('section', box('container', text('Since 1998'), heading('Quiet <em>rooms</em>')), heading('Later'));
  const root = page(hero, box('section', text('Only a line')), box('section', box('container')));
  expect(names(root)).toEqual(['Quiet rooms', 'Only a line', 'Section 3']);
  expect(sections(root)[0].node).toBe(hero);
});

it('looks into a box around the whole page', () => {
  const inner = [box('section', heading('One')), box('section', heading('Two'))];
  expect(names(page(box('container', ...inner)))).toEqual(['One', 'Two']);
  // A lone section with text of its own is the part.
  expect(names(page(box('section', heading('One'), text('More'))))).toEqual(['One']);
  expect(names(page())).toEqual([]);
});

it('tells sections with the same heading apart and keeps names short', () => {
  expect(names(page(box('section', heading('Work')), box('section', heading('Work'))))).toEqual(['Work', 'Work (2)']);
  expect(names(page(box('section', heading('a'.repeat(200)))))[0]).toHaveLength(60);
});
