import { readable } from '../ui/time';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { isRecord } from '../state/guards';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { headers } from './api';
import { bypassHeader } from './approvals';
import { review as words } from '../words/review';

/** What has a draft that can be reviewed and scheduled. */
export type Kind = 'page' | 'item';

type Action = 'submit' | 'approve' | 'request_changes' | 'withdraw';

/** What a decision did, for the person who made it. */
export function decided(action: Action, next: Pick<ApprovalState, 'required' | 'submitted_by'>, publisher: boolean): string {
  if (action === 'approve') return words.did.approve(publisher);
  if (action === 'request_changes') return words.did.request_changes(next.submitted_by ?? '');
  if (action === 'submit') return words.did.submit;
  return next.required ? words.did.takenBack : words.did.noLonger;
}

export type ApprovalState = {
  status: 'unenrolled' | 'draft' | 'in_review' | 'changes_requested' | 'approved';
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
export function approvalHint(value: Pick<ApprovalState, 'status' | 'conflict' | 'can_approve'>): string {
  if (value.status !== 'in_review' || value.can_approve) return '';
  return value.conflict ? words.wait[value.conflict] : words.wait.others;
}

export function Approval({
  id,
  kind = 'page',
  one = kind === 'page' ? 'page' : 'post',
  value,
  update,
  busy,
  wait,
  publish,
}: {
  id: string;
  kind?: Kind;
  /** What sentences call it. */
  one?: string;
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
  const hint = approvalHint(value);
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
          : Error(words.failed);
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
          {words.state[value.status === 'unenrolled' && value.required ? 'needed' : value.status]}
        </summary>
        {optional && <p>{words.optional}</p>}
        {value.status === 'unenrolled' && value.required && <p>{words.required(one)}</p>}
        {value.submitted_by && (
          <p>
            {words.sentBy(value.submitted_by)}
            {value.reviewed_by && <> · {words.lookedAt(value.reviewed_by)}</>}
          </p>
        )}
        {value.note && <blockquote>{value.note}</blockquote>}
        {hint && <p>{hint}</p>}
        {(value.can_submit || value.can_approve || value.can_request_changes) && (
          <label>
            {words.note}
            <textarea
              rows={2}
              maxLength={2000}
              disabled={busy}
              value={note}
              placeholder={
                value.can_request_changes ? words.noteToAuthor : words.noteToReviewer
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
              {words.send}
            </Button>
          )}
          {value.can_approve && (
            <Button variant="primary" disabled={busy} onClick={() => act('approve')}>
              {words.approve}
            </Button>
          )}
          {value.can_request_changes && (
            <Button disabled={busy || !note.trim()} onClick={() => act('request_changes')}>
              {words.ask}
            </Button>
          )}
          {value.can_withdraw && (
            <Button variant="ghost" disabled={busy} onClick={() => confirmRemoval(true)}>
              {value.required ? words.takeBack : words.noLonger}
            </Button>
          )}
        </div>
        {confirming && (
          <section>
            <p>
              {value.required ? words.takeBackSure(one) : words.noLongerSure(one)}
            </p>
            <Button disabled={busy} onClick={() => confirmRemoval(false)}>
              {words.keep}
            </Button>
            <Button variant="danger" disabled={busy} onClick={() => act('withdraw')}>
              {words.yes}
            </Button>
          </section>
        )}
        {errors.rest()}
      </details>
      {value.history.length > 0 && (
        <details class="review-more">
          <summary>{words.history}</summary>
          <ol>
            {value.history.map((step) => (
              <li key={step.at + step.action}>
                <div>
                  <strong>{step.by || words.former}</strong> {words.steps[step.action] ?? step.action}
                  {step.current && ` · ${words.thisVersion}`}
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
          <summary>{words.skip}</summary>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              done();
              publish(bypassHeader(reason));
            }}
          >
            <label>
              {words.skipReason}
              <Input
                required
                minLength={3}
                maxLength={200}
                value={reason}
                disabled={busy}
                onInput={(e) => explain(e.currentTarget.value)}
              />
            </label>
            <p>{words.skipHint}</p>
            <Button variant="danger" type="submit" disabled={busy || reason.trim().length < 3}>
              {words.skipNow}
            </Button>
          </form>
        </details>
      )}
    </>
  );
}
