import { readable } from '../ui/time';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { isRecord } from '../state/guards';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { headers } from './api';
import { bypassHeader } from './approvals';
import { t } from '../words';

/** What has a draft that can be reviewed and scheduled. */
export type Kind = 'page' | 'item';

const labels = {
  unenrolled: t('pages.Approval.request_editorial_review'),
  draft: t('pages.Approval.draft_changed_review_required'),
  in_review: t('pages.Approval.awaiting_review'),
  changes_requested: t('pages.Approval.changes_requested'),
  approved: t('pages.Approval.approved'),
};
const steps: Record<string, string> = {
  submitted: t('pages.Approval.sent_it_for_review'),
  approved: t('pages.Approval.approved_it'),
  changes_requested: t('pages.Approval.requested_changes'),
  withdrawn: t('pages.Approval.removed_the_requirement'),
};

type Action = 'submit' | 'approve' | 'request_changes' | 'withdraw';

/** What a decision did, for the person who made it. */
export function decided(action: Action, next: Pick<ApprovalState, 'required' | 'submitted_by'>, publisher: boolean): string {
  const author = next.submitted_by || t('pages.Approval.the_author');
  if (action === 'approve') {
    return `You approved this draft. ${publisher ? t('pages.Approval.you_can_publish_it_now') : t('pages.Approval.an_editor_or_owner_can')}`;
  }
  if (action === 'request_changes') return `You asked for changes. ${author} finds your note here and in the inbox.`;
  if (action === 'submit') return t('pages.Approval.you_sent_this_draft_for');
  return next.required ? t('pages.Approval.you_withdrew_this_draft_from') : t('pages.Approval.this_page_can_be_published');
}

export type ApprovalState = {
  status: keyof typeof labels;
  revision: string;
  note: string;
  submitted_by: string | null;
  reviewed_by: string | null;
  /** The site asks for approval of everything. */
  required: boolean;
  can_submit: boolean;
  can_approve: boolean;
  /** Why this person cannot approve it. */
  conflict: 'submitted' | 'edited' | null;
  can_request_changes: boolean;
  can_withdraw: boolean;
  can_bypass: boolean;
  history: { action: string; by: string | null; note: string; at: number; current: boolean }[];
};

/** Whether the draft, exactly as it is, may be published. */
export function isReady(value: Pick<ApprovalState, 'status' | 'required'>): boolean {
  return value.status === 'approved' || (value.status === 'unenrolled' && !value.required);
}

/** Whether the review section starts open. It is optional only for people who can publish without it. */
export function reviewFirst(
  value: Pick<ApprovalState, 'status' | 'required' | 'can_submit'>,
  canPublish: boolean,
): boolean {
  return value.status !== 'unenrolled' || value.required || (value.can_submit && !canPublish);
}

/** What stands between this person and an approval, in their own words. */
export function approvalHint(value: Pick<ApprovalState, 'status' | 'conflict' | 'can_approve'>, kind: Kind = 'page'): string {
  if (value.status !== 'in_review' || value.can_approve) return '';
  if (value.conflict === 'submitted') return t('pages.Approval.you_sent_this_draft_for_2');
  if (value.conflict === 'edited') {
    return t('pages.Approval.you_changed_this_draft_since');
  }
  return `Somebody who can approve will find this ${kind} in the inbox and the publishing calendar.`;
}

export function Approval({
  id,
  kind = 'page',
  value,
  update,
  busy,
  wait,
  publish,
}: {
  id: string;
  kind?: Kind;
  value: ApprovalState;
  update: (next: ApprovalState) => void;
  busy: boolean;
  wait: (busy: boolean) => void;
  /** Given to those who can publish. */
  publish?: (headers: Record<string, string>) => void;
}) {
  const [note, write] = useState('');
  const [reason, explain] = useState('');
  const errors = useFieldErrors();
  const { done } = useUnsaved(!!note.trim() || !!reason.trim());
  const [confirming, confirmRemoval] = useState(false);
  const optional = value.status === 'unenrolled' && !value.required;
  const hint = approvalHint(value, kind);
  const [said, say] = useState('');
  const answer = useRef<HTMLParagraphElement>(null);
  // The button that was pressed is gone and the dialog is shorter, so neither shows what happened.
  useLayoutEffect(() => {
    if (!said) return;
    answer.current?.focus({ preventScroll: true });
    answer.current?.scrollIntoView({ block: 'nearest' });
  }, [said]);
  async function act(action: Action) {
    confirmRemoval(false);
    say('');
    wait(true);
    errors.clear();
    try {
      const r = await fetch(`/api/editor/${kind}s/${encodeURIComponent(id)}/approval`, {
        method: 'POST',
        headers: headers(document.cookie),
        body: JSON.stringify({ action, revision: value.revision, note: note.trim() }),
      });
      const result: unknown = await r.json().catch(() => null);
      if (!r.ok) {
        throw isRecord(result) && typeof result.message === 'string'
          ? result
          : Error(t('pages.Approval.could_not_save_the_review'));
      }
      const next = result as ApprovalState;
      update(next);
      write('');
      say(decided(action, next, !!publish));
    } catch (e) {
      errors.fail(e);
    } finally {
      wait(false);
    }
  }
  return (
    <>
      {said && (
        <p class="review-said" ref={answer} tabIndex={-1}>
          {said}
        </p>
      )}
      <details class="editorial-review" open={reviewFirst(value, !!publish)}>
        <summary>
          {value.status === 'unenrolled' && value.required ? t('pages.Approval.review_required_before_publishing') : labels[value.status]}
        </summary>
        {optional && (
          <p>
            {t('pages.Approval.sending_it_stops_any_scheduled')}
          </p>
        )}
        {value.status === 'unenrolled' && value.required && (
          <p>{t('pages.Approval.this_site_publishes_only_after', { value: kind === 'page' ? t('pages.Approval.a_page') : t('pages.Approval.an_item') })}</p>
        )}
        {value.submitted_by && (
          <p>
            {t('pages.Approval.submitted_by', { submitted_by: value.submitted_by })}
            {value.reviewed_by && <> {t('pages.Approval.reviewed_by', { reviewed_by: value.reviewed_by })}</>}
          </p>
        )}
        {value.note && <blockquote>{value.note}</blockquote>}
        {hint && <p>{hint}</p>}
        {(value.can_submit || value.can_approve || value.can_request_changes) && (
          <label>
            {t('pages.Approval.review_note')}
            <textarea
              rows={2}
              maxLength={2000}
              disabled={busy}
              value={note}
              placeholder={
                value.can_request_changes
                  ? t('pages.Approval.required_when_requesting_changes')
                  : t('pages.Approval.optional_context_for_the_reviewer')
              }
              onInput={(e) => write(e.currentTarget.value)}
              {...errors.at('note')}
            />
            {errors.note('note')}
          </label>
        )}
        <div>
          {value.can_submit && (
            <Button disabled={busy} onClick={() => act('submit')}>
              {t('pages.Approval.send_for_review')}
            </Button>
          )}
          {value.can_approve && (
            <Button variant="primary" disabled={busy} onClick={() => act('approve')}>
              {t('pages.Approval.approve_draft')}
            </Button>
          )}
          {value.can_request_changes && (
            <Button disabled={busy || !note.trim()} onClick={() => act('request_changes')}>
              {t('pages.Approval.request_changes')}
            </Button>
          )}
          {value.can_withdraw && (
            <Button variant="ghost" disabled={busy} onClick={() => confirmRemoval(true)}>
              {value.required ? t('pages.Approval.withdraw_review') : t('pages.Approval.remove_requirement')}
            </Button>
          )}
        </div>
        {confirming && (
          <section>
            <p>
              {value.required
                ? t('pages.Approval.the_review_starts_over_the', { kind })
                : t('pages.Approval.editors_will_be_able_to', { kind })}
            </p>
            <Button disabled={busy} onClick={() => confirmRemoval(false)}>
              {t('pages.Approval.keep_review')}
            </Button>
            <Button variant="danger" disabled={busy} onClick={() => act('withdraw')}>
              {t('pages.Approval.confirm_removal')}
            </Button>
          </section>
        )}
        {errors.rest()}
      </details>
      {value.history.length > 0 && (
        <details class="review-more">
          <summary>{t('pages.Approval.review_history')}</summary>
          <ol>
            {value.history.map((step) => (
              <li key={step.at + step.action}>
                <div>
                  <strong>{step.by || t('pages.Approval.former_member')}</strong> {steps[step.action] ?? step.action}
                  {step.current && t('pages.Approval.this_version')}
                  {step.note && <p>{step.note}</p>}
                </div>
                <time dateTime={new Date(step.at).toISOString()}>{readable(step.at)}</time>
              </li>
            ))}
          </ol>
        </details>
      )}
      {publish && value.can_bypass && !isReady(value) && (
        <details class="review-more">
          <summary>{t('pages.Approval.publish_without_approval')}</summary>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              done();
              publish(bypassHeader(reason));
            }}
          >
            <label>
              {t('pages.Approval.reason')}
              <Input
                required
                minLength={3}
                maxLength={200}
                value={reason}
                disabled={busy}
                onInput={(e) => explain(e.currentTarget.value)}
              />
            </label>
            <p>{t('pages.Approval.only_owners_can_do_this')}</p>
            <Button variant="danger" type="submit" disabled={busy || reason.trim().length < 3}>
              {t('pages.Approval.publish_now')}
            </Button>
          </form>
        </details>
      )}
    </>
  );
}
