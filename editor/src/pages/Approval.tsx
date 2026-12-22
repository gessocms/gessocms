import { useState } from 'preact/hooks';
import { isRecord } from '../state/guards';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { headers } from './api';
import { bypassHeader } from './approvals';

/** What has a draft that can be reviewed and scheduled. */
export type Kind = 'page' | 'item';

const labels = {
  unenrolled: 'Request editorial review',
  draft: 'Draft changed · Review required',
  in_review: 'Awaiting review',
  changes_requested: 'Changes requested',
  approved: 'Approved',
};
const steps: Record<string, string> = {
  submitted: 'sent it for review',
  approved: 'approved it',
  changes_requested: 'requested changes',
  withdrawn: 'removed the requirement',
};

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
  if (value.conflict === 'submitted') return 'You sent this draft for review, so somebody else has to approve it.';
  if (value.conflict === 'edited') {
    return 'You changed this draft since it was last approved, so somebody else has to approve it.';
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
  async function act(action: 'submit' | 'approve' | 'request_changes' | 'withdraw') {
    confirmRemoval(false);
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
          : Error('Could not save the review. Check your permissions and retry.');
      }
      update(result as ApprovalState);
      write('');
    } catch (e) {
      errors.fail(e);
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <details class="editorial-review" open={reviewFirst(value, !!publish)}>
        <summary>
          {value.status === 'unenrolled' && value.required ? 'Review required before publishing' : labels[value.status]}
        </summary>
        {optional && (
          <p>
            Submitting stops any scheduled release. Somebody else must approve this draft and future changes.
          </p>
        )}
        {value.status === 'unenrolled' && value.required && (
          <p>This site publishes {kind === 'page' ? 'a page' : 'an item'} only after somebody else has approved it.</p>
        )}
        {value.submitted_by && (
          <p>
            Submitted by {value.submitted_by}
            {value.reviewed_by && <> · Reviewed by {value.reviewed_by}</>}
          </p>
        )}
        {value.note && <blockquote>{value.note}</blockquote>}
        {hint && <p>{hint}</p>}
        {(value.can_submit || value.can_approve || value.can_request_changes) && (
          <label>
            Review note
            <textarea
              rows={2}
              maxLength={2000}
              disabled={busy}
              value={note}
              placeholder={
                value.can_request_changes
                  ? 'Required when requesting changes'
                  : 'Optional context for the reviewer'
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
              Submit for review
            </Button>
          )}
          {value.can_approve && (
            <Button variant="primary" disabled={busy} onClick={() => act('approve')}>
              Approve draft
            </Button>
          )}
          {value.can_request_changes && (
            <Button disabled={busy || !note.trim()} onClick={() => act('request_changes')}>
              Request changes
            </Button>
          )}
          {value.can_withdraw && (
            <Button variant="ghost" disabled={busy} onClick={() => confirmRemoval(true)}>
              {value.required ? 'Withdraw review' : 'Remove requirement'}
            </Button>
          )}
        </div>
        {confirming && (
          <section>
            <p>
              {value.required
                ? `The review starts over. The ${kind} still needs an approval before it can be published.`
                : `Editors will be able to publish this ${kind} without approval.`}
            </p>
            <Button disabled={busy} onClick={() => confirmRemoval(false)}>
              Keep review
            </Button>
            <Button variant="danger" disabled={busy} onClick={() => act('withdraw')}>
              Confirm removal
            </Button>
          </section>
        )}
        {errors.rest()}
      </details>
      {value.history.length > 0 && (
        <details class="review-more">
          <summary>Review history</summary>
          <ol>
            {value.history.map((step) => (
              <li key={step.at + step.action}>
                <div>
                  <strong>{step.by || 'Former member'}</strong> {steps[step.action] ?? step.action}
                  {step.current && ' · this version'}
                  {step.note && <p>{step.note}</p>}
                </div>
                <time dateTime={new Date(step.at).toISOString()}>{new Date(step.at).toLocaleString()}</time>
              </li>
            ))}
          </ol>
        </details>
      )}
      {publish && value.can_bypass && !isReady(value) && (
        <details class="review-more">
          <summary>Publish without approval</summary>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              done();
              publish(bypassHeader(reason));
            }}
          >
            <label>
              Reason
              <Input
                required
                minLength={3}
                maxLength={200}
                value={reason}
                disabled={busy}
                onInput={(e) => explain(e.currentTarget.value)}
              />
            </label>
            <p>Only owners can do this. The reason is kept in the audit log.</p>
            <Button variant="danger" type="submit" disabled={busy || reason.trim().length < 3}>
              Publish now
            </Button>
          </form>
        </details>
      )}
    </>
  );
}
