import { useEffect, useRef } from 'preact/hooks';
import type { Node } from '../state/types';
import { boundTree, loadBound } from './bound';
import { openFrame } from './document';
import { loadSite } from './site';

/** A read-only page or item template, drawn as it would publish. `inert` keeps it out of the tab order. */
export function PagePreview({ pageId, root, title, inert }: {
  pageId: string; root: Node; title: string; inert?: boolean;
}) {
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
      frame.contentWindow?.postMessage({ type: 'gesso:site', site: around }, '*');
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
