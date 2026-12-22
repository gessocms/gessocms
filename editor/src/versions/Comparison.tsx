import { useEffect, useMemo, useState } from 'preact/hooks';
import { PagePreview } from '../canvas/PagePreview';
import type { Node } from '../state/types';
import { getVersionRoot, type VersionSummary } from './api';
import { compareTrees } from './compareTrees';

export function Comparison({ siteId, pageId, version, draft, isNode }: {
  siteId: string;
  pageId: string;
  version: VersionSummary;
  draft: Node;
  isNode: (value: unknown) => value is Node;
}) {
  const [source, setSource] = useState<{ saved: Node }>();
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const request = new AbortController();
    void getVersionRoot(siteId, pageId, version.id, request.signal).then((saved) => {
      if (request.signal.aborted) return;
      if (!isNode(saved)) throw new Error('Unexpected response from the server.');
      setSource({ saved });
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
          <PagePreview pageId={pageId} root={source.saved} title="Saved version preview" />
        </figure>
        <figure>
          <figcaption>Current draft</figcaption>
          <PagePreview pageId={pageId} root={draft} title="Current draft preview" />
        </figure>
      </div>
    </div>
  );
}
