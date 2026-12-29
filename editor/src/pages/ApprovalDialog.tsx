import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Ask, NOBODY, type Person } from '../publish/Ask';
import { can } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { follow } from '../ui/route';
import { deskChanged } from './deskChanged';
import { bypassHeader, type Change, type Send } from './approvals';
import { t } from '../words';

export const MIN_REASON = 3;

/** Open the dialog and wait for the outcome. See `withApproval`. */
export function askForApproval<T>(change: Change | null, send?: Send<T>): Promise<{ value: T } | undefined> {
  const place = document.body.appendChild(document.createElement('div'));
  return new Promise((resolve) => {
    const close = (result?: { value: T }) => {
      render(null, place);
      place.remove();
      resolve(result);
    };
    render(<ApprovalDialog change={change} send={send} close={close} />, place);
  });
}

function ApprovalDialog<T>({
  change,
  send,
  close,
}: {
  change: Change | null;
  send?: Send<T>;
  close: (result?: { value: T }) => void;
}) {
  const [message, setMessage] = useState('');
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState('');
  const [asked, choose] = useState(NOBODY);
  const [people, know] = useState<Person[]>([]);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(!sent && (!!message.trim() || !!reason.trim() || asked !== NOBODY));
  useEffect(() => {
    if (!change) return;
    const query = new URLSearchParams({ kind: change.kind, ...(change.drafts && { drafts: change.drafts.join(',') }) });
    // Without the list, everybody who may approve is asked.
    request<{ reviewers: Person[] }>(`/sites/${encodeURIComponent(change.siteId)}/reviews/reviewers?${query}`).then(({ reviewers }) => know(reviewers), () => {});
  }, []);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    errors.clear();
    try {
      await action();
    } catch (cause) {
      errors.fail(cause);
      setBusy(false);
    }
  }

  const submit = () =>
    run(async () => {
      const { siteId, kind, targetId, change: what, corrects } = change!;
      const { id } = await request<{ id: string }>('/sites/' + encodeURIComponent(siteId) + '/reviews', {
        method: 'POST',
        body: { kind, targetId, change: what, corrects, message: message.trim(), reviewers: asked.reviewers, due_on: asked.due || null },
      });
      setBusy(false);
      setSent(id);
      change!.sent?.();
      deskChanged();
    });

  if (sent) {
    return (
      <Dialog title={t('pages.ApprovalDialog.sent_for_review')} class="approval-dialog" onDismiss={() => close()}>
        <p role="status">
          {t('pages.ApprovalDialog.nothing_has_changed_on_the')}
        </p>
        <div class="confirm-actions">
          <a class="g-button" href={'?request=' + encodeURIComponent(sent)} onClick={(event) => { close(); follow(event); }}>{t('pages.ApprovalDialog.look_at_the_request')}</a>
          <Button variant="primary" onClick={() => close()}>
            {t('pages.ApprovalDialog.done')}
          </Button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog title={t('pages.ApprovalDialog.approval_required')} class="approval-dialog" onDismiss={() => !busy && mayClose() && close()}>
      <p>
        {change
          ? t('pages.ApprovalDialog.this_change_would_be_visible')
          : t('pages.ApprovalDialog.this_would_change_the_live')}
      </p>
      {change && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void submit();
          }}
        >
          <label>
            {t('pages.ApprovalDialog.message_for_the_reviewer')}
            <textarea
              rows={3}
              maxLength={1000}
              value={message}
              disabled={busy}
              placeholder={t('pages.ApprovalDialog.optional')}
              onInput={(event) => setMessage(event.currentTarget.value)}
              {...errors.at('message')}
            />
            {errors.note('message')}
          </label>
          <Ask people={people} value={asked} set={choose} disabled={busy} errors={errors} />
          {errors.note('reviewers')}
          <Button variant="primary" type="submit" disabled={busy}>
            {t('pages.ApprovalDialog.send_for_review')}
          </Button>
        </form>
      )}
      {send && can('bypassApproval') && (
        <details open={!change}>
          <summary>{t('pages.ApprovalDialog.go_ahead_without_approval')}</summary>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              void run(async () => close({ value: await send(bypassHeader(reason)) }));
            }}
          >
            <label>
              {t('pages.ApprovalDialog.reason')}
              <Input
                required
                minLength={MIN_REASON}
                maxLength={200}
                value={reason}
                disabled={busy}
                onInput={(event) => setReason(event.currentTarget.value)}
              />
            </label>
            <p>{t('pages.ApprovalDialog.the_reason_is_kept_in')}</p>
            <Button variant="danger" type="submit" disabled={busy || reason.trim().length < MIN_REASON}>
              {t('pages.ApprovalDialog.make_this_change_now')}
            </Button>
          </form>
        </details>
      )}
      {errors.rest()}
    </Dialog>
  );
}
