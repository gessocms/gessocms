import { blockOf } from '../blocks/registry';

/** What somebody works with who writes. Most boxes are for building the page. */
export function written(kind: string): boolean {
  const block = blockOf(kind);
  return kind === 'collection-list' || (!!block && (!block.box || !!block.plain));
}
