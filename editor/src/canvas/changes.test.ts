import { describe, expect, it } from 'vitest';
import type { Node } from '../state';
import { changes } from './changes';

const node = (id: string, children: Node[] = [], props: object = {}, kind = 'section') => ({ id, kind, props, children }) as unknown as Node;
const text = (id: string, words = id) => node(id, [], { text: words }, 'text');

/** What the canvas does with them. */
function put(from: Node, [first, ...rest]: number[], to: Node, own: boolean): Node {
  if (first !== undefined) return { ...from, children: from.children.map((c, i) => (i === first ? put(c, rest, to, own) : c)) } as Node;
  return own ? ({ ...to, children: from.children } as Node) : to;
}
const apply = (from: Node, to: Node) => changes(from, to).reduce((all, [at, n, own]) => put(all, at, n, own), from);

describe('changes', () => {
  const page = node('page', [node('a', [text('one'), text('two')]), node('b', [text('three')])]);
  const [a, b] = page.children as [Node, Node];

  it('names one block when one text is typed in', () => {
    const now = { ...page, children: [{ ...a, children: [a.children[0]!, text('two', 'New')] }, b] } as Node;
    expect(changes(page, now)).toEqual([[[0, 1], text('two', 'New'), true]]);
    expect(changes(page, page)).toEqual([]);
  });

  it('leaves out the children of a block that has another look', () => {
    const now = { ...page, children: [{ ...a, style: { color: 'red' } }, b] } as Node;
    expect(changes(page, now)).toEqual([[[0], { ...a, style: { color: 'red' }, children: [] }, true]]);
    const back = { ...a } as Node & { style?: object };
    delete back.style;
    expect(changes(now, { ...page, children: [back, b] } as Node)).toHaveLength(1);
  });

  it('sends a shared part whole', () => {
    const part = (own: object) => node('p', [], { part: 'x', own }, 'part');
    const from = node('page', [part({})]);
    const to = { ...from, children: [part({ t: 1 })] } as Node;
    expect(changes(from, to)).toEqual([[[0], part({ t: 1 }), false]]);
  });

  it('gives the new page after any edits', () => {
    let seed = 20261224;
    const dice = (sides: number) => (seed = (seed * 48271) % 2147483647) % sides;
    let made = 0;
    const edit = (at: Node): Node => {
      const children = [...at.children];
      const i = dice(children.length + 1);
      const child = children[i];
      if (child?.children.length && dice(3)) children[i] = edit(child);
      else if (!child) children.push(node(`n${made++}`, [text(`n${made++}`)]));
      else if (dice(4) === 0) children.splice(i, 1);
      else if (dice(4) === 0) children.reverse();
      else children[i] = { ...child, props: { text: `${made++}` } } as Node;
      return { ...at, children } as Node;
    };
    let from = page;
    for (let step = 0; step < 500; step++) {
      let to = edit(from);
      if (dice(2)) to = edit(to);
      expect(apply(from, to)).toEqual(to);
      from = to.children.length ? to : page;
    }
  });
});
