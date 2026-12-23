import { useEffect, useRef } from 'preact/hooks';
import type { Node } from '../state/types';
import { boundTree, loadBound } from './bound';
import { openFrame } from './document';
import { loadSite, onlyPart } from './site';

type Props = {
  pageId: string;
  root: Node;
  title: string;
  /** Keep it out of the tab order. */
  inert?: boolean;
  /** Draw `root` alone, without the header, menu, footer and plugin output. */
  part?: boolean;
};

/** A read-only page or item template, drawn as it would publish. */
export function PagePreview({ pageId, root, title, inert, part }: Props) {
  const ref = useRef<HTMLIFrameElement>(null);
  useEffect(() => {
    const frame = ref.current!;
    const request = new AbortController();
    const site = loadSite(pageId, request.signal);
    const bound = boundTree(root) && loadBound(pageId, root, {}, request.signal);
    const onMessage = async (e: MessageEvent) => {
      if (e.source !== frame.contentWindow || e.data?.type !== 'gesso:ready') return;
      const [around, values] = await Promise.all([site, bound]);
      if (request.signal.aborted) return;
      frame.contentWindow?.postMessage({ type: 'gesso:site', site: part ? onlyPart(around) : around }, '*');
      frame.contentWindow?.postMessage({ type: 'gesso:tree', tree: root, bound: values, preview: true }, '*');
    };
    addEventListener('message', onMessage);
    openFrame(frame);
    return () => {
      request.abort();
      removeEventListener('message', onMessage);
    };
  }, [pageId, root]);
  return <iframe ref={ref} title={title} sandbox="allow-scripts" referrerpolicy="no-referrer" tabIndex={inert ? -1 : 0} />;
}
