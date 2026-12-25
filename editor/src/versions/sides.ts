import type { Node } from '../state/types';
import { diffTrees } from './compareTrees';
import { CAME, dyeText, rest, reword, unfold, WENT, wrap, type Dyed } from './dye';

/** Both states of a page, each with what the other does not have marked. */
export function dyeSides(before: Node, after: Node): [Dyed, Dyed] {
  const found = diffTrees(before, after);
  const side = (root: Node, own: 'before' | 'after'): Dyed => {
    const marks: string[] = [];
    const differs = new Map(found.flatMap((one) => (one[own] ? [[one[own]!.id, one] as const] : [])));
    const [kind, mark] = own === 'before' ? (['was', WENT] as const) : (['now', CAME] as const);
    const visit = (node: Node): Node => {
      const one = differs.get(node.id);
      const children = node.children.map(visit);
      if (!one) return { ...node, children } as Node;
      const { before: was, after: now } = one;
      if (!was || !now || one.kind === 'moved' || JSON.stringify(rest(was)) !== JSON.stringify(rest(now))) marks.push(node.id);
      const shown = !was || !now ? reword(node, (text) => wrap(text, mark)) : reword(node, (text, key) => {
        const [a, b] = [was, now].map(({ props }) => (props as Record<string, unknown>)[key]);
        return a === b || typeof a !== 'string' || typeof b !== 'string' ? text : dyeText(a, b, kind);
      });
      return { ...shown, children } as Node;
    };
    return { root: unfold(visit(root), (id) => differs.has(id)), marks, changed: found.length > 0 };
  };
  return [side(before, 'before'), side(after, 'after')];
}
