import type { Names } from '../../look/names';
import type { Node } from '../../state';
import { classesOf } from './apply';
import { styleAt, type State } from './breakpoints';

type At = Parameters<typeof styleAt>[1];

/** What the styles that a block wears set, those of its words first. */
export const wornBy = (node: Node, names: Pick<Names, 'text' | 'buttons' | 'classes'> | undefined): Record<string, string> => {
  const look = 'look' in node.props && (node.kind === 'button' ? names?.buttons : names?.text)?.find(({ id }) => id === (node.props as { look?: string }).look);
  const wears = classesOf(node);
  return Object.assign({}, look && look.style, ...(names?.classes ?? []).filter(({ id }) => wears.includes(id)).map(({ style }) => style));
};

/** The color of the text around a block. It has it too, as long as nothing says otherwise. */
export function colorAround(node: Node, id: string, at: At, names: Parameters<typeof wornBy>[1], state: State | '' = '', seen = 'var(--site-ink)'): string | undefined {
  if (node.id === id) return node.kind === 'link' ? 'var(--site-link)' : seen;
  const all: Record<string, string | undefined> = { ...wornBy(node, names), ...node.style };
  const here = (state && all[state + 'color']) || styleAt({ style: all, props: {} } as Node, at).color || seen;
  for (const child of node.children) {
    const found = colorAround(child, id, at, names, state, here);
    if (found) return found;
  }
}
