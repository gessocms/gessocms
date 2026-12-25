import type { Node } from '../state/types';

interface At {
  parent: Node;
  /** From the page down to `parent`. */
  around: Node[];
}

/** A row of a table, and a cell in one. A table keeps the same number of cells in every row. */
export const isRow = ({ parent }: Pick<At, 'parent'>): boolean => parent.kind === 'table';
export const isCell = ({ parent, around }: At): boolean => around.at(-2)?.kind === 'table' && parent.kind === 'container';
