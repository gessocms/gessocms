import { useArrived } from '../ui/arrived';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import { approvalHint, decided, lookAgain, type ApprovalState } from '../pages/Approval';
import { can } from '../state/role';
import { Button, Close } from '../ui/controls';
import { Ask, AskedLine, NOBODY } from './Ask';
import { useRound } from './round';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import type { Node } from '../state/types';
import { describeSettings, gistOf, gistOfDetails, type PageSettings } from '../versions/describe';
import type { Subject } from './subject';
import './reviewBar.css';
import { t } from '../words';

interface Props {
  subject: Subject;
  /** Changes when the draft was saved. The review is read again then. */
  stamp: string;
  /** What the draft changes, in one line. Absent for a page. */
  gist?: () => Promise<string>;
  /** There is nothing for this person to decide. */
  otherwise: () => void;
  /** Show what the draft changes. */
  compare: () => void;
  /** Given to those who can publish. */
  publish?: () => Promise<void>;
  /** The review moved on. */
  changed?: () => void;
  close: () => void;
}

const decides = (value: ApprovalState) => value.can_approve || value.can_request_changes;

type Side = PageSettings & { root: Node };
/** A change of the words says more than one of the title or the address. */
async function gistOfPage(id: string): Promise<string> {
  const { live, draft } = await request<{ draft: Side; live: Side | null }>(`/pages/${encodeURIComponent(id)}/comparison`);
  return live ? gistOf(live.root, draft.root) || gistOfDetails(describeSettings(live, draft)) : '';
}

/** The review of a colleague, below the text that it is about. The text stays open, and nothing lies over it. */
export function ReviewBar({ subject, stamp, gist = () => gistOfPage(subject.id), otherwise, compare, publish, changed, close }: Props) {
  const { kind, id } = subject;
  const path = `/${kind}s/${encodeURIComponent(id)}/approval`;
  const [value, setValue] = useState<ApprovalState>();
  const [failed, fail] = useState('');
  const [change, tell] = useState('');
  const [note, write] = useState('');
  const [ask, choose] = useState(NOBODY);
  const [said, say] = useState('');
  const [busy, wait] = useState(false);
  const [attempt, retry] = useState(0);
  const errors = useFieldErrors();
  const { done, mayClose } = useUnsaved(!!note.trim());
  const bar = useRef<HTMLElement>(null);
  const answer = useRef<HTMLParagraphElement>(null);
  const began = useRef(false);

  useEffect(() => {
    let live = true;
    fail('');
    (async () => {
      if (!began.current) await subject.flush();
      const next = await request<ApprovalState>(path);
      if (!live) return;
      if (!began.current && !decides(next)) return otherwise();
      // After the review, so that the text on screen is never older than what gets approved.
      if (!began.current) await subject.refresh();
      began.current = true;
      const line = decides(next) ? await gist().catch(() => '') : '';
      if (!live) return;
      setValue(next);
      tell(line);
      // It was sent again after what they said about it: the next round begins here.
      if (next.status === 'in_review' && decides(next)) say('');
    })().catch((cause: unknown) => live && fail(messageOf(cause)));
    return () => void (live = false);
  }, [stamp, attempt]);
  useArrived(failed, () => retry((n) => n + 1));
  // Somebody else decided it, or the author sent it again.
  useRound(id, () => !busy && retry((n) => n + 1));

  // The text ends above the bar, however many lines the bar has.
  useLayoutEffect(() => {
    const root = document.documentElement;
    const measure = () => root.style.setProperty('--review-bar', `${bar.current!.offsetHeight}px`);
    measure();
    const watch = typeof ResizeObserver === 'undefined' ? undefined : new ResizeObserver(measure);
    watch?.observe(bar.current!);
    return () => {
      watch?.disconnect();
      root.style.removeProperty('--review-bar');
    };
  }, []);
  // The bar comes last on the screen. Who asked for the review goes on there, unless they are writing already.
  const shown = !!value || !!failed;
  useLayoutEffect(() => {
    if (shown && !document.activeElement?.closest('input, textarea, select, [contenteditable]')) bar.current?.focus({ preventScroll: true });
  }, [shown]);
  useLayoutEffect(() => {
    if (said) answer.current?.focus({ preventScroll: true });
    // What had the focus is gone, and somebody asks again.
    else if (value && document.activeElement === document.body) bar.current?.focus({ preventScroll: true });
  }, [said]);

  async function act(action: 'approve' | 'request_changes' | 'submit', online = false) {
    if (busy || !value) return;
    errors.clear();
    if (action === 'request_changes' && !note.trim()) return errors.fail(fieldProblem('note', t('publish.review.needsNote')));
    wait(true);
    try {
      await subject.flush();
      const next = await request<ApprovalState>(path, { method: 'POST', body: { action, revision: value.revision, note: note.trim(), ...(action === 'submit' && { reviewers: ask.reviewers, due_on: ask.due || null }) } });
      write('');
      choose(NOBODY);
      setValue(next);
      if (online && publish) {
        done();
        await subject.refresh();
        await publish();
        return close();
      }
      await subject.refresh();
      changed?.();
      say(decided(action, next, !!publish));
    } catch (cause) {
      errors.fail(cause);
      // Somebody wrote in the meantime: what is on screen and what gets approved have to be the same again.
      if (cause instanceof RequestError && cause.status === 409) {
        await subject.refresh().catch(() => {});
        retry((n) => n + 1);
      }
    } finally {
      wait(false);
    }
  }

  const open = value && !said ? value : undefined;
  const hint = open && (lookAgain(open) || approvalHint(open));
  return (
    <section class="review-bar" ref={bar} tabIndex={-1} aria-label={t('publish.review.title')} aria-busy={busy}>
      <div class="review-bar-head">
        {said
          ? <p key="said" ref={answer} tabIndex={-1} role="status">{said}</p>
          : failed
            ? <p role="alert">{failed} <Button onClick={() => retry((n) => n + 1)}>{t('publish.panel.again')}</Button></p>
            : !open
              ? <p role="status">{t('publish.panel.loading')}</p>
              : <p>
                <strong>{open.submitted_by ? t('publish.review.asks', { name: open.submitted_by }) : t('publish.review.title')}</strong>
                {open.note && <q>{open.note}</q>}
              </p>}
        <Close label={t('publish.review.close')} disabled={busy} onClick={() => mayClose() && close()} />
      </div>
      {open && decides(open) && <p class="review-bar-change">
        {change && <span>{change}</span>} <Button variant="ghost" onClick={compare}>{t('publish.review.compare')}</Button>
      </p>}
      {open && <AskedLine asked={open.asked} due={open.due_on} />}
      {open?.outside && (open.outside.length > 0
        ? <details class="review-bar-outside" open>
          <summary>{t('suggest.outside.title', { count: open.outside.length })}</summary>
          <ul>{open.outside.map(({ what, url }) => <li key={what + url}><code>{url}</code></li>)}</ul>
        </details>
        : <p class="review-bar-inside">{t('suggest.outside.none')}</p>)}
      {open && (hint
        ? <p class="review-bar-hint">{hint}</p>
        : open.can_approve && can('edit') && <p class="review-bar-hint">{t('publish.review.edits')}</p>)}
      {open && (
        <div class="review-bar-act">
          {(decides(open) || open.can_submit) && <label>
            <span class="sr-only">{t('pages.review.note')}</span>
            <textarea rows={1} maxLength={2000} disabled={busy} value={note} placeholder={open.can_request_changes ? t('publish.review.note') : t('pages.review.noteToReviewer')}
              onInput={(e) => write(e.currentTarget.value)} {...errors.at('note')} />
            {errors.note('note')}
          </label>}
          {open.can_submit && !decides(open) && <Ask people={open.can_ask ?? []} value={ask} set={choose} disabled={busy} errors={errors} />}
          <div class="review-bar-buttons">
            {open.can_request_changes && <Button disabled={busy} onClick={() => void act('request_changes')}>{t('pages.review.ask')}</Button>}
            {open.can_approve && <Button variant={publish ? undefined : 'primary'} disabled={busy} onClick={() => void act('approve')}>{t('pages.review.approve')}</Button>}
            {open.can_approve && publish && <Button variant="primary" disabled={busy} onClick={() => void act('approve', true)}>{t('publish.review.approvePublish')}</Button>}
            {open.can_submit && !decides(open) && <Button variant="primary" disabled={busy} onClick={() => void act('submit')}>{t('pages.review.send')}</Button>}
          </div>
        </div>
      )}
      {errors.rest()}
    </section>
  );
}
