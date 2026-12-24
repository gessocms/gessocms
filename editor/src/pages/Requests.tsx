import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Button, Dialog, Table } from '../ui/controls';
import { othersText } from '../publish/others';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { requestHint, rowName, shown, STATUS_LABELS, type RequestSummary, type RequestView } from './requestLogic';
import { Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import { Skeleton } from '../ui/kit';
import { t } from '../words';


/** One request: what would change, and the decision. */
export function RequestDialog({ id, close, decided }: { id: string; close: () => void; decided: () => void }) {
  const [view, setView] = useState<RequestView>();
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(!!note.trim());
  const path = '/reviews/' + encodeURIComponent(id);
  const status = useRef<HTMLParagraphElement>(null);
  const [answered, answer] = useState(false);
  // The button that was pressed is gone. The new status says what came of it.
  useLayoutEffect(() => {
    if (answered) status.current?.focus();
  }, [answered]);

  function load() {
    return request<RequestView>(path).then(setView);
  }
  useEffect(() => {
    load().catch((cause) => setError(messageOf(cause)));
  }, [id]);

  async function decide(action: 'approve' | 'decline' | 'withdraw') {
    if (!view) return;
    setBusy(true);
    errors.clear();
    try {
      setView(await request<RequestView>(path, { method: 'POST', body: { action, digest: view.digest, note: note.trim() } }));
      setNote('');
      answer(true);
    } catch (cause) {
      errors.fail(cause);
      // The refusal may be about something this view does not show yet.
      await load().catch(() => {});
    } finally {
      setBusy(false);
      decided();
    }
  }

  return (
    <Dialog title={view?.title ?? t('pages.Requests.review_request')} class="request-dialog" onDismiss={() => !busy && mayClose() && close()}>
      {!view && !error && <Skeleton label={t('pages.Requests.loading_the_request')} />}
      {view && (
        <>
          <p ref={status} tabIndex={-1}>
            <strong>{STATUS_LABELS[view.status]}</strong> · {view.requestedBy || t('pages.Requests.former_member')}, {readable(view.requestedAt)}
          </p>
          {view.message && <blockquote>{view.message}</blockquote>}
          {view.changes.length > 0 && (
            <Table caption={t('pages.Requests.what_would_change')}>
              <thead>
                <tr>
                  <th scope="col">{t('pages.Requests.what')}</th>
                  <th scope="col">{t('pages.Requests.now')}</th>
                  <th scope="col">{t('pages.Requests.after')}</th>
                </tr>
              </thead>
              <tbody>
                {view.changes.map((change) => (
                  <tr key={change.path}>
                    <th scope="row">{rowName(change.path)}</th>
                    <td>{shown(change.before, change.path)}</td>
                    <td>{shown(change.after, change.path)}</td>
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
          {view.replaces.map(({ path, text, by }) => (
            <div class="request-replaces" key={path}>
              <p><strong>{t('pages.Requests.replaces')}</strong> {rowName(path)}, {othersText(by)}.</p>
              <blockquote>{shown(text, path)}</blockquote>
            </div>
          ))}
          {view.waiting.length > 0 && <p><strong>{t('publish.others.title')}</strong> {othersText(view.waiting)}.</p>}
          {view.moreChanges > 0 && <p>{t('pages.Requests.and_more_differences', { moreChanges: view.moreChanges })}</p>}
          {view.reviewedAt !== null && (
            <p>
              {view.reviewedBy || t('pages.Requests.gesso')}, {readable(view.reviewedAt)}
            </p>
          )}
          {view.note && <blockquote>{view.note}</blockquote>}
          {requestHint(view) && <p>{requestHint(view)}</p>}
          {(view.canApprove || view.canDecline) && (
            <label>
              {t('pages.Requests.note')}
              <textarea
                rows={2}
                maxLength={1000}
                value={note}
                disabled={busy}
                placeholder={t('pages.Requests.optional_the_person_who_asked')}
                onInput={(event) => setNote(event.currentTarget.value)}
                {...errors.at('note')}
              />
              {errors.note('note')}
            </label>
          )}
          {errors.rest()}
          <div class="confirm-actions">
            {view.canWithdraw && (
              <Button disabled={busy} onClick={() => void decide('withdraw')}>
                {t('pages.Requests.withdraw_request')}
              </Button>
            )}
            {view.canDecline && (
              <Button variant="danger" disabled={busy} onClick={() => void decide('decline')}>
                {t('pages.Requests.decline')}
              </Button>
            )}
            {view.canApprove && !view.outdated && (
              <Button variant="primary" disabled={busy} onClick={() => void decide('approve')}>
                {t('pages.Requests.approve_and_apply')}
              </Button>
            )}
          </div>
        </>
      )}
      {error && <Problem>{error}</Problem>}
    </Dialog>
  );
}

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
