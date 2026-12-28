import { readable } from '../ui/time';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { AskAi } from '../assist/offer';
import { isRecord } from '../state/guards';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { Ask, AskedLine, NOBODY, type Person } from '../publish/Ask';
import { headers } from '../api/csrf';
import { bypassHeader } from './approvals';
import { STATE } from './reviewStates';
import { t } from '../words';

const WAIT = { submitted: t('pages.review.wait.submitted'), edited: t('pages.review.wait.edited') };
const STEPS: Record<string, string> = {
  submitted: t('pages.review.steps.submitted'),
  approved: t('pages.review.steps.approved'),
  changes_requested: t('pages.review.steps.changes_requested'),
  withdrawn: t('pages.review.steps.withdrawn'),
};

/** What has a draft that can be reviewed and scheduled. */
export type Kind = 'page' | 'item';

type Action = 'submit' | 'approve' | 'request_changes' | 'withdraw';

/** What a decision did, for the person who made it. */
export function decided(action: Action, next: Pick<ApprovalState, 'required' | 'submitted_by'>, publisher: boolean): string {
  if (action === 'approve') return publisher ? t('pages.review.did.approve') : t('pages.review.did.approveOnly');
  if (action === 'request_changes') return next.submitted_by ? t('pages.review.did.request_changes', { author: next.submitted_by }) : t('pages.review.did.request_changes_author');
  if (action === 'submit') return t('pages.review.did.submit');
  return next.required ? t('pages.review.did.takenBack') : t('pages.review.did.noLonger');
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
  /** Names of others who can approve it, once it changed after somebody had looked at it. */
  reviewers?: string[];
  /** Where the draft leads that the live version does not. Only for whoever decides about it. */
  outside?: { what: 'link' | 'embed' | 'picture' | 'redirect'; url: string }[];
  /** Whom somebody asked. Nobody means everybody who may approve it. */
  asked?: Person[];
  due_on?: string | null;
  /** Whom this person can ask. */
  can_ask?: Person[];
  history: { action: string; by: string | null; note: string; at: number; current: boolean }[];
};

/** Whether the draft, exactly as it is, may be published. */
export function isReady(value: Pick<ApprovalState, 'status' | 'required'>): boolean {
  return value.status === 'approved' || (value.status === 'unenrolled' && !value.required);
}

/**
 * Somebody asked for a review of a draft that has changed since, and the site asks for none: an owner,
 * who can end the review, may publish it as it is, too.
 */
export const mayGoAnyway = (value: Partial<Pick<ApprovalState, 'status' | 'required' | 'can_bypass'>>): boolean =>
  value.status === 'draft' && value.required === false && !!value.can_bypass;

/** Whether the review section starts open. It is optional only for people who can publish without it. */
export function reviewFirst(
  value: Pick<ApprovalState, 'status' | 'required' | 'can_submit'>,
  canPublish: boolean,
): boolean {
  return value.status !== 'unenrolled' || value.required || (value.can_submit && !canPublish);
}

/** Why a draft that somebody had looked at cannot go online any more, and who can help. */
export function lookAgain(value: Pick<ApprovalState, 'status' | 'history' | 'reviewers'> & Partial<Pick<ApprovalState, 'required' | 'can_bypass'>>): string {
  const { status, history, reviewers = [] } = value;
  if (status !== 'draft') return '';
  const why = history[0]?.action === 'approved' ? t('pages.Approval.this_was_changed_after_it') : t('pages.Approval.this_was_changed_after_it_2');
  const who = new Intl.ListFormat('en', { type: 'disjunction' }).format(reviewers);
  if (mayGoAnyway(value)) return [t('pages.Approval.once_more_or_as_it_is'), who && t('pages.Approval.can_approve_it', { who })].filter(Boolean).join(' ');
  return `${why} ${who ? t('pages.Approval.can_approve_it', { who }) : t('pages.Approval.nobody_else_can_approve_it')}`;
}

/** What stands between this person and an approval, in their own words. */
export function approvalHint(value: Pick<ApprovalState, 'status' | 'conflict' | 'can_approve'>): string {
  if (value.status !== 'in_review' || value.can_approve) return '';
  return value.conflict ? WAIT[value.conflict] : t('pages.review.wait.others');
}

export function Approval({
  id,
  kind = 'page',
  one = kind === 'page' ? t('api.persist.page') : t('pages.Approval.post'),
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
  const [ask, choose] = useState(NOBODY);
  const errors = useFieldErrors();
  const { done } = useUnsaved(!!note.trim() || !!reason.trim());
  const [confirming, confirmRemoval] = useState(false);
  // The button that publishes is below, and ends the review.
  const anyway = mayGoAnyway(value);
  const optional = value.status === 'unenrolled' && !value.required;
  const hint = lookAgain(value) || approvalHint(value);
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
        body: JSON.stringify({ action, revision: value.revision, note: note.trim(), ...(action === 'submit' && { reviewers: ask.reviewers, due_on: ask.due || null }) }),
      });
      const result: unknown = await r.json().catch(() => null);
      if (!r.ok) {
        throw isRecord(result) && typeof result.message === 'string'
          ? result
          : Error(t('pages.review.failed'));
      }
      const next = result as ApprovalState;
      update(next);
      write('');
      choose(NOBODY);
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
          {anyway ? t('pages.Approval.changed_after_its_review') : STATE[value.status === 'unenrolled' && value.required ? 'needed' : value.status]}
        </summary>
        {optional && <p>{t('pages.review.optional')}</p>}
        {value.status === 'unenrolled' && value.required && <p>{t('pages.review.required', { one })}</p>}
        {value.submitted_by && (
          <p>
            {t('pages.review.sentBy', { name: value.submitted_by })}
            {value.reviewed_by && <> · {t('pages.review.lookedAt', { name: value.reviewed_by })}</>}
          </p>
        )}
        {value.note && <blockquote>{value.note}</blockquote>}
        {hint && <p>{hint}</p>}
        <AskedLine asked={value.asked} due={value.due_on} />
        {(value.can_submit || value.can_approve || value.can_request_changes) && (
          <label>
            {t('pages.review.note')}
            <textarea
              rows={2}
              maxLength={2000}
              disabled={busy}
              value={note}
              placeholder={
                value.can_request_changes ? t('pages.review.noteToAuthor') : t('pages.review.noteToReviewer')
              }
              onInput={(e) => write(e.currentTarget.value)}
              {...errors.at('note')}
            />
            {errors.note('note')}
          </label>
        )}
        {can('edit') && (value.can_submit || value.can_approve) && (
          <AskAi disabled={busy} want={() => ({ what: 'summary', kind, id, keep: value.can_submit })} done={write}>{t('pages.Approval.summary')}</AskAi>
        )}
        {value.can_submit && <Ask people={value.can_ask ?? []} value={ask} set={choose} disabled={busy} errors={errors} />}
        <div>
          {value.can_submit && (
            <Button disabled={busy} onClick={() => act('submit')}>
              {t('pages.review.send')}
            </Button>
          )}
          {value.can_approve && (
            <Button variant="primary" disabled={busy} onClick={() => act('approve')}>
              {t('pages.review.approve')}
            </Button>
          )}
          {value.can_request_changes && (
            <Button disabled={busy || !note.trim()} onClick={() => act('request_changes')}>
              {t('pages.review.ask')}
            </Button>
          )}
          {value.can_withdraw && !(anyway && publish) && (
            <Button variant="ghost" disabled={busy} onClick={() => confirmRemoval(true)}>
              {value.required ? t('pages.review.takeBack') : value.status === 'approved' ? t('pages.review.withdraw') : t('pages.review.noLonger')}
            </Button>
          )}
        </div>
        {confirming && (
          <section>
            <p>
              {value.required ? t('pages.review.takeBackSure', { one }) : t('pages.review.noLongerSure', { one })}
            </p>
            <Button disabled={busy} onClick={() => confirmRemoval(false)}>
              {t('pages.review.keep')}
            </Button>
            <Button variant="danger" disabled={busy} onClick={() => act('withdraw')}>
              {t('pages.review.yes')}
            </Button>
          </section>
        )}
        {errors.rest()}
      </details>
      {value.history.length > 0 && (
        <details class="review-more">
          <summary>{t('pages.review.history')}</summary>
          <ol>
            {value.history.map((step) => (
              <li key={step.at + step.action}>
                <div>
                  <strong>{step.by || t('pages.review.former')}</strong> {STEPS[step.action] ?? step.action}
                  {step.current && ` · ${t('pages.review.thisVersion')}`}
                  {step.note && <p>{step.note}</p>}
                </div>
                <time dateTime={new Date(step.at).toISOString()}>{readable(step.at)}</time>
              </li>
            ))}
          </ol>
        </details>
      )}
      {publish && value.can_bypass && !isReady(value) && !anyway && (
        <details class="review-more">
          <summary>{t('pages.review.skip')}</summary>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              done();
              publish(bypassHeader(reason));
            }}
          >
            <label>
              {t('pages.review.skipReason')}
              <Input
                required
                minLength={3}
                maxLength={200}
                value={reason}
                disabled={busy}
                onInput={(e) => explain(e.currentTarget.value)}
              />
            </label>
            <p>{t('pages.review.skipHint')}</p>
            <Button variant="danger" type="submit" disabled={busy || reason.trim().length < 3}>
              {t('pages.review.skipNow')}
            </Button>
          </form>
        </details>
      )}
    </>
  );
}
