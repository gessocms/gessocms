import { useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { headers } from './api';

const labels = {
  unenrolled: 'Request editorial review',
  draft: 'Draft changed · Review required',
  in_review: 'Awaiting review',
  changes_requested: 'Changes requested',
  approved: 'Approved',
};
export type ApprovalState = {
  status: keyof typeof labels;
  revision: string;
  note: string;
  submitted_by: string | null;
  reviewed_by: string | null;
  can_submit: boolean;
  can_approve: boolean;
  can_request_changes: boolean;
  can_withdraw: boolean;
};

export function Approval({
  id,
  value,
  update,
  busy,
  wait,
}: {
  id: string;
  value: ApprovalState;
  update: (next: ApprovalState) => void;
  busy: boolean;
  wait: (busy: boolean) => void;
}) {
  const [note, write] = useState('');
  const [error, fail] = useState('');
  const [confirming, confirmRemoval] = useState(false);
  const optional = value.status === 'unenrolled';
  async function act(action: 'submit' | 'approve' | 'request_changes' | 'withdraw') {
    confirmRemoval(false);
    wait(true);
    fail('');
    try {
      const r = await fetch('/api/editor/pages/' + encodeURIComponent(id) + '/approval', {
        method: 'POST',
        headers: headers(document.cookie),
        body: JSON.stringify({ action, revision: value.revision, note: note.trim() }),
      });
      if (!r.ok)
        throw Error(
          r.status === 409
            ? 'The review or draft changed. Reload the page before continuing.'
            : 'Could not save the review. Check your permissions and retry.',
        );
      update(await r.json());
      write('');
    } catch (e) {
      fail((e as Error).message);
    } finally {
      wait(false);
    }
  }
  return (
    <details class="editorial-review" open={!optional}>
      <summary>{labels[value.status]}</summary>
      {optional && (
        <p>
          Submitting stops any scheduled release. Another editor or owner must approve this draft and future
          changes.
        </p>
      )}
      {value.submitted_by && (
        <p>
          Submitted by {value.submitted_by}
          {value.reviewed_by && <> · Reviewed by {value.reviewed_by}</>}
        </p>
      )}
      {value.note && <blockquote>{value.note}</blockquote>}
      {value.status === 'in_review' && !value.can_approve && (
        <p>Another editor or owner can review this page from the publishing calendar.</p>
      )}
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
          />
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
            Remove requirement
          </Button>
        )}
      </div>
      {confirming && (
        <section>
          <p>Editors will be able to publish this page without approval.</p>
          <Button disabled={busy} onClick={() => confirmRemoval(false)}>
            Keep review
          </Button>
          <Button variant="danger" disabled={busy} onClick={() => act('withdraw')}>
            Confirm removal
          </Button>
        </section>
      )}
      {error && <p role="alert">{error}</p>}
    </details>
  );
}
