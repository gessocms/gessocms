import { useEffect, useRef } from 'preact/hooks';
import type { Node } from '../state/types';
import { boundTree, loadBound } from './bound';
import { openFrame } from './document';
import { loadSite, onlyPart } from './site';
import { partIds, placeParts } from '../parts/parts';

type Props = {
  pageId: string;
  root: Node;
  title: string;
  /** Keep it out of the tab order. */
  inert?: boolean;
  /** Draw `root` alone, without the header, menu, footer and plugin output. */
  part?: boolean;
  /** The item that an item template is shown with. */
  item?: string;
  /** Blocks to point out, in a tree whose words carry the marks of versions/dye.ts. Its shared parts are in place already. */
  marks?: string[];
};

/** A read-only page or item template, drawn as it would publish. */
export function PagePreview({ pageId, root, title, inert, part, item, marks }: Props) {
  const ref = useRef<HTMLIFrameElement>(null);
  useEffect(() => {
    const frame = ref.current!;
    const abort = new AbortController();
    const site = loadSite(pageId, abort.signal);
    const drawn = !marks && partIds(root).length
      ? site.then((around) => placeParts(String(around?.siteId), [root], abort.signal)).then(([tree]) => tree, () => root)
      : root;
    const bound = boundTree(root) && loadBound(pageId, root, item ? { item } : {}, abort.signal);
    const onMessage = async (e: MessageEvent) => {
      if (e.source !== frame.contentWindow || e.data?.type !== 'gesso:ready') return;
      const [around, values, tree] = await Promise.all([site, bound, drawn]);
      if (abort.signal.aborted) return;
      frame.contentWindow?.postMessage({ type: 'gesso:site', site: part ? onlyPart(around) : around }, '*');
      frame.contentWindow?.postMessage({ type: 'gesso:tree', tree, bound: values, preview: true, marks, dyed: !!marks }, '*');
    };
    addEventListener('message', onMessage);
    openFrame(frame);
    return () => {
      abort.abort();
      removeEventListener('message', onMessage);
    };
  }, [pageId, root, item]);
  return <iframe ref={ref} title={title} sandbox="allow-scripts" referrerpolicy="no-referrer" tabIndex={inert ? -1 : 0} />;
}
