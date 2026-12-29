import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Skeleton } from '../ui/kit';
import { Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import { STATUS_LABELS, type RequestSummary } from './requestStatus';
import { t } from '../words';

/** Requests that somebody has decided, newest first. */
export function DecidedRequests({ siteId, open }: { siteId: string; open: (id: string) => void }) {
  const [rows, setRows] = useState<RequestSummary[]>();
  const [next, setNext] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  async function load(before?: string) {
    setBusy(true);
    setError('');
    try {
      const query = '?status=decided' + (before ? '&before=' + encodeURIComponent(before) : '');
      const batch = await request<{ requests: RequestSummary[]; nextBefore: string | null }>(
        '/sites/' + encodeURIComponent(siteId) + '/reviews' + query,
      );
      setRows((old) => (before ? [...(old ?? []), ...batch.requests] : batch.requests));
      setNext(batch.nextBefore);
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => void load(), [siteId]);

  return (
    <>
      {error && (
        <Problem retry={() => void load()}>{error}</Problem>
      )}
      {!rows && busy && <Skeleton label={t('pages.Requests.loading_decisions')} />}
      {rows?.length === 0 && <p>{t('pages.Requests.no_decisions_yet')}</p>}
      {rows && rows.length > 0 && (
        <ul class="inbox-list">
          {rows.map((row) => (
            <li key={row.id}>
              <div>
                <small>
                  {STATUS_LABELS[row.status]}
                  {row.reviewedBy && ' · ' + row.reviewedBy}
                </small>
                <button type="button" class="inbox-open" onClick={() => open(row.id)}>
                  {row.title}
                </button>
                {row.note && <p>{row.note}</p>}
              </div>
              {row.reviewedAt !== null && (
                <time dateTime={new Date(row.reviewedAt).toISOString()}>{readable(row.reviewedAt)}</time>
              )}
            </li>
          ))}
        </ul>
      )}
      {next && (
        <button class="quiet" disabled={busy} onClick={() => void load(next)}>
          {t('pages.Requests.older_decisions')}
        </button>
      )}
    </>
  );
}
