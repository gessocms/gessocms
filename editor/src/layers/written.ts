import { blockOf, type BlockKind } from '../blocks/registry';

/** The sign of a block in the lists where people choose or find one. */
export const SIGNS: Partial<Record<BlockKind, string>> = {
  heading: 'H',
  text: 'T',
  button: '▭',
  link: '↗',
  image: '▧',
  embed: '▣',
  icon: '★',
  video: '▶',
  divider: '—',
  accordion: '⌄',
  form: '▤',
  'collection-list': '☰',
  part: '◫',
};

/** What somebody works with who writes. Most boxes are for building the page. */
export function written(kind: string): boolean {
  const block = blockOf(kind);
  return kind === 'collection-list' || (!!block && (!block.box || !!block.plain));
}
