/** What the built-in AI changes on a page. Loads with its first suggestion: whoever only opens the panel needs none of it. */
import { useMemo } from 'preact/hooks';
import { useNames } from '../../look/site';
import type { Node } from '../../state/types';
import { Rows, rowsOfPage } from '../../suggest/Rows';
import { diffTrees } from '../../versions/compareTrees';
import { dyeTree } from '../../versions/dye';
import { t } from '../../words';

/** The page with what goes and what comes in it, and the blocks to mark. */
export function marked(before: Node, after: Node): [Node, string[]] {
  const dyed = dyeTree(before, after);
  const edited = diffTrees(before, after).filter(({ kind }) => kind === 'edited').map((one) => one.after!.id);
  return [dyed.root, [...new Set([...dyed.marks, ...edited])]];
}

/** Every change, whether or not the model says so. */
export function Compared({ before, after, siteId }: { before: Node; after: Node; siteId?: string }) {
  const rows = useMemo(() => rowsOfPage(before, after), [before, after]);
  const names = useNames(rows.some(({ css }) => css) ? siteId : undefined);
  if (!rows.length) return null;
  return <>
    <p class="ai-count">{t('suggest.changes', { count: new Set(rows.map(({ key }) => key)).size })}</p>
    <Rows rows={rows} names={names} />
  </>;
}
