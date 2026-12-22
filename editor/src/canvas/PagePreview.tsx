import { useEffect, useRef } from 'preact/hooks';
import type { Node } from '../state/types';
import { openFrame } from './document';
import { listFields, loadSite } from './site';

type Props = {
  pageId: string;
  root: Node;
  title: string;
  /** Keep it out of the tab order. */
  inert?: boolean;
  /** Draw `root` alone, without the header, menu and footer of the site. */
  part?: boolean;
};

/** A read-only page, drawn as it would publish. */
export function PagePreview({ pageId, root, title, inert, part }: Props) {
  const ref = useRef<HTMLIFrameElement>(null);
  useEffect(() => {
    const frame = ref.current!;
    const request = new AbortController();
    const site = loadSite(pageId, listFields(root), request.signal);
    const onMessage = async (e: MessageEvent) => {
      if (e.source !== frame.contentWindow || e.data?.type !== 'gesso:ready') return;
      const around = await site;
      if (request.signal.aborted) return;
      frame.contentWindow?.postMessage({ type: 'gesso:site', site: around && part ? { ...around, before: [], after: [] } : around }, '*');
      frame.contentWindow?.postMessage({ type: 'gesso:tree', tree: root, preview: true }, '*');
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
