import { useEffect, useMemo, useState } from 'preact/hooks';
import { PagePreview } from '../canvas/PagePreview';
import type { Node } from '../state/types';
import { getVersionRoot, type VersionSummary } from './api';
import { compareTrees } from './compareTrees';
import { t } from '../words';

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
      if (!isNode(saved)) throw new Error(t('versions.Comparison.unexpected_response_from_the_server'));
      setSource({ saved });
    }).catch((err: unknown) => {
      if (!request.signal.aborted) setError(err instanceof Error ? err.message : t('versions.Comparison.preview_unavailable'));
    });
    return () => request.abort();
  }, [siteId, pageId, version.id, isNode, attempt]);
  const counts = useMemo(() => source && compareTrees(source.saved, draft), [source, draft]);
  if (error) return (
    <div class="version-feedback">
      <p role="alert">{error}</p>
      <button type="button" class="content-link" onClick={() => { setError(''); retry(attempt + 1); }}>{t('versions.Comparison.retry')}</button>
    </div>
  );
  if (!source || !counts) return <p class="version-feedback" role="status">{t('versions.Comparison.loading_comparison')}</p>;
  const changed = Object.values(counts).some(Boolean);
  return (
    <div class="version-comparison">
      <div class="version-results" role="status" aria-label={t('versions.Comparison.changes_in_the_current_draft')}>
        {changed ? Object.entries(counts).map(([kind, count]) => (
          <span key={kind}><strong>{count}</strong> {kind}</span>
        )) : <span>{t('versions.Comparison.no_page_element_changes')}</span>}
      </div>
      <div class="version-previews">
        <figure>
          <figcaption>{t('versions.Comparison.saved_version')} <strong>{version.name || t('versions.Comparison.unnamed_version')}</strong></figcaption>
          <PagePreview pageId={pageId} root={source.saved} title={t('versions.Comparison.saved_version_preview')} />
        </figure>
        <figure>
          <figcaption>{t('versions.Comparison.current_draft')}</figcaption>
          <PagePreview pageId={pageId} root={draft} title={t('versions.Comparison.current_draft_preview')} />
        </figure>
      </div>
    </div>
  );
}
