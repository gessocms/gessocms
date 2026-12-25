import { blockOf } from '../blocks/registry';

/** What somebody works with who writes. Most boxes are for building the page; a list and a table have fields of their own. */
export function written(kind: string): boolean {
  const block = blockOf(kind);
  return kind === 'collection-list' || kind === 'table' || (!!block && (!block.box || !!block.plain));
}
