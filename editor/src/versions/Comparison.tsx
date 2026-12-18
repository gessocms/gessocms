import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { Node } from '../state/types';
import { getVersionRoot, type VersionSummary } from './api';
import { compareTrees } from './compareTrees';

function Preview({ root, title, html }: { root: Node; title: string; html: string }) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    if (loaded) {
      frame.current?.contentWindow?.postMessage({ type: 'gesso:tree', tree: root, preview: true }, '*');
    }
  }, [loaded, root]);
  return (
    <iframe
      ref={frame}
      title={title}
      sandbox="allow-scripts"
      referrerpolicy="no-referrer"
      srcDoc={html}
      onLoad={() => setLoaded(true)}
    />
  );
}

export function Comparison({ siteId, pageId, version, draft, isNode }: {
  siteId: string;
  pageId: string;
  version: VersionSummary;
  draft: Node;
  isNode: (value: unknown) => value is Node;
}) {
  const [source, setSource] = useState<{ saved: Node; html: string }>();
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const request = new AbortController();
    const url = './frame.js';
    void Promise.all([
      getVersionRoot(siteId, pageId, version.id, request.signal),
      import.meta.env.DEV ? import('../canvas/frame') : import(/* @vite-ignore */ url),
    ]).then(([saved, frame]) => {
      if (request.signal.aborted) return;
      if (!isNode(saved)) throw new Error('Unexpected response from the server.');
      setSource({ saved, html: frame.FRAME_SRCDOC });
    }).catch((err: unknown) => {
      if (!request.signal.aborted) setError(err instanceof Error ? err.message : 'Preview unavailable.');
    });
    return () => request.abort();
  }, [siteId, pageId, version.id, isNode, attempt]);
  const counts = useMemo(() => source && compareTrees(source.saved, draft), [source, draft]);
  if (error) return (
    <div class="version-feedback">
      <p role="alert">{error}</p>
      <button type="button" class="content-link" onClick={() => { setError(''); retry(attempt + 1); }}>Retry</button>
    </div>
  );
  if (!source || !counts) return <p class="version-feedback" role="status">Loading comparison…</p>;
  const changed = Object.values(counts).some(Boolean);
  return (
    <div class="version-comparison">
      <div class="version-results" role="status" aria-label="Changes in the current draft">
        {changed ? Object.entries(counts).map(([kind, count]) => (
          <span key={kind}><strong>{count}</strong> {kind}</span>
        )) : <span>No page element changes</span>}
      </div>
      <div class="version-previews">
        <figure>
          <figcaption>Saved version <strong>{version.name || 'Unnamed version'}</strong></figcaption>
          <Preview root={source.saved} title="Saved version preview" html={source.html} />
        </figure>
        <figure>
          <figcaption>Current draft</figcaption>
          <Preview root={draft} title="Current draft preview" html={source.html} />
        </figure>
      </div>
    </div>
  );
}
