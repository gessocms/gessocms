import { useEffect, useRef } from 'preact/hooks';
import { request } from '../api/request';
import type { Node } from '../state/types';
import { openFrame } from './document';
import { listFields, loadSite } from './site';

/** A read-only page, drawn as it would publish, or an item template with one item. `inert` keeps it out of the tab order. */
export function PagePreview({ pageId, root, title, inert, item }: {
  pageId: string; root: Node; title: string; inert?: boolean; item?: string;
}) {
  const ref = useRef<HTMLIFrameElement>(null);
  useEffect(() => {
    const frame = ref.current!;
    const abort = new AbortController();
    const site = loadSite(pageId, listFields(root), abort.signal);
    const bound = item && request(`/pages/${encodeURIComponent(pageId)}/bound?item=${encodeURIComponent(item)}`, { signal: abort.signal }).catch(() => null);
    const onMessage = async (e: MessageEvent) => {
      if (e.source !== frame.contentWindow || e.data?.type !== 'gesso:ready') return;
      const [around, values] = await Promise.all([site, bound]);
      if (abort.signal.aborted) return;
      frame.contentWindow?.postMessage({ type: 'gesso:site', site: around }, '*');
      frame.contentWindow?.postMessage({ type: 'gesso:tree', tree: root, bound: values || undefined, preview: true }, '*');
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
