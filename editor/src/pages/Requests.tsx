import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Button, Dialog, Table } from '../ui/controls';
import { AskedLine } from '../publish/Ask';
import { othersText } from '../publish/others';
import { loadZone } from '../publish/siteZone';
import { Own, MODES, Reached } from '../locations/Reached';
import { clock, said } from '../locations/say';
import type { Look } from '../locations/model';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { Frames } from '../ui/Frames';
import { follow } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { askFor, type ChangeKind } from './approvals';
import { isBack, placeOf, requestHint, rowName, shown, STATUS_LABELS, whereText, type RequestSummary, type RequestView, type Seen } from './requestLogic';
import { viewUrl } from './views';
import { Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

/** A change for many locations, as whoever sent it saw it: what, where, when, and what becomes of what locations have of their own. */
function Many({ look }: { look: Seen }) {
  const { act, where, few, from, until } = look.change!;
  const field = look.field ?? undefined;
  const says = said(act, field ? [field] : []);
  const seen = look as Look;
  return (
    <>
      <dl class="request-many">
        {says.length > 0 && <div><dt>{t('pages.Requests.what')}</dt><dd>{look.entry && <strong>{look.entry}</strong>}{says.map((line, n) => <p key={n}>{line}</p>)}</dd></div>}
        <div><dt>{t('pages.requestLogic.where')}</dt><dd>{whereText(where)}</dd></div>
        {few && <div><dt>{t('pages.requestLogic.first_at')}</dt><dd>{few.join(', ')}</dd></div>}
        {from && <div><dt>{t('pages.requestLogic.from')}</dt><dd>{clock(from)}</dd></div>}
        {until && <div><dt>{t('pages.requestLogic.until')}</dt><dd>{clock(until)}</dd></div>}
      </dl>
      <div class="loc-look">
        <Reached seen={seen} act={act} field={field} count={few ? Math.min(few.length, seen.of) : seen.of} />
        {seen.own_count > 0 && 'mode' in act && <div class="loc-modes"><p>{t('locations.ChangeForm.own', { count: seen.own_count })} <strong>{MODES[act.mode]}</strong></p><Own seen={seen} act={act} field={field} /></div>}
      </div>
    </>
  );
}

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
    return Promise.all([request<RequestView>(path), loadZone().catch(() => {})]).then(([found]) => setView(found));
  }
  useEffect(() => {
    load().catch((cause) => setError(messageOf(cause)));
  }, [id]);

  async function decide(action: 'approve' | 'decline' | 'withdraw' | 'leave') {
    if (!view) return;
    errors.clear();
    if (action === 'decline' && !note.trim()) return errors.fail(fieldProblem('note', t('publish.review.needsNote')));
    setBusy(true);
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

  /** The same once more, for one that nothing was wrong with, or that is about something which has changed. */
  const again = ({ siteId, kind, targetId, change }: RequestView) => askFor({
    siteId, kind: kind as ChangeKind, targetId, change, corrects: id,
    drafts: kind === 'pages.publish' ? (change as { ids: string[] }).ids : kind === 'location.trial' ? [targetId] : undefined,
    sent: () => { decided(); close(); },
  });
  const many = view?.look?.change ? view.look : undefined;
  // The change itself says it better, unless one that is there already is corrected.
  const rows = !view || (many && !view.changes.some(({ before }) => before !== null)) ? [] : view.changes;
  const back = !!view && isBack(view);
  const place = back ? (view.kind === 'location.change' ? `${viewUrl('changes')}&correct=${encodeURIComponent(id)}` : placeOf(view)) : undefined;

  return (
    <Dialog title={view?.title ?? t('pages.Requests.review_request')} class="request-dialog" onDismiss={() => !busy && mayClose() && close()}>
      {!view && !error && <Skeleton label={t('pages.Requests.loading_the_request')} />}
      {view && (
        <>
          <p ref={status} tabIndex={-1}>
            <strong>{STATUS_LABELS[view.status]}</strong> · {view.requestedBy || t('pages.Requests.former_member')}, {readable(view.requestedAt)}
          </p>
          {view.message && <blockquote>{view.message}</blockquote>}
          {view.status === 'pending' && <AskedLine asked={view.asked} due={view.dueOn} />}
          {many && <Many look={many} />}
          {rows.length > 0 && (
            <Table caption={t('pages.Requests.what_would_change')}>
              <thead>
                <tr>
                  <th scope="col">{t('pages.Requests.what')}</th>
                  <th scope="col">{t('pages.Requests.now')}</th>
                  <th scope="col">{t('pages.Requests.after')}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((change) => (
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
          {rows.length > 0 && view.moreChanges > 0 && <p>{t('pages.Requests.and_more_differences', { moreChanges: view.moreChanges })}</p>}
          {!!view.look?.frames?.length && <Frames frames={view.look.frames} label={t('pages.Requests.how_it_will_look')} />}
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
                placeholder={view.canDecline ? t('publish.review.note') : t('pages.Requests.optional_the_person_who_asked')}
                onInput={(event) => setNote(event.currentTarget.value)}
                {...errors.at('note')}
              />
              {errors.note('note')}
            </label>
          )}
          {errors.rest()}
          {back && <p>{t('pages.Requests.it_came_back')}</p>}
          <div class="confirm-actions">
            {back && <>
              <Button variant="ghost" disabled={busy} onClick={() => void decide('leave')}>{t('pages.review.keep')}</Button>
              <Button disabled={busy} onClick={() => void again(view)}>{t('pages.Requests.send_it_again')}</Button>
              {place && <a class="g-button g-button--primary" href={place} onClick={follow}>{view.kind === 'location.change' ? t('pages.Requests.correct_it') : t('pages.Requests.change_it_there')}</a>}
            </>}
            {view.canWithdraw && (
              <Button disabled={busy} onClick={() => void decide('withdraw')}>
                {t('pages.Requests.withdraw_request')}
              </Button>
            )}
            {view.canDecline && (
              <Button disabled={busy} onClick={() => void decide('decline')}>
                {t('pages.review.ask')}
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
