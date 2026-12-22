import { render } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { can } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import { bypassHeader, type Change, type Send } from './approvals';

export const MIN_REASON = 3;

/** Open the dialog and wait for the outcome. See `withApproval`. */
export function askForApproval<T>(change: Change | null, send: Send<T>): Promise<{ value: T } | undefined> {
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
  send: Send<T>;
  close: (result?: { value: T }) => void;
}) {
  const [message, setMessage] = useState('');
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [sent, setSent] = useState(false);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (cause) {
      setError(messageOf(cause));
      setBusy(false);
    }
  }

  const submit = () =>
    run(async () => {
      const { siteId, ...body } = change!;
      await request('/sites/' + encodeURIComponent(siteId) + '/reviews', {
        method: 'POST',
        body: { ...body, message: message.trim() },
      });
      setBusy(false);
      setSent(true);
    });

  if (sent) {
    return (
      <Dialog title="Sent for review" class="approval-dialog" onDismiss={() => close()}>
        <p role="status">
          Nothing has changed on the site yet. The change is made when somebody else approves it. You can follow it in the
          inbox.
        </p>
        <div class="confirm-actions">
          <Button variant="primary" onClick={() => close()}>
            Done
          </Button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog title="Approval required" class="approval-dialog" onDismiss={() => !busy && close()}>
      <p>
        {change
          ? 'This change would be visible on the site, so somebody else has to approve it first.'
          : 'This would change the live site without a review. Only an owner can go ahead.'}
      </p>
      {change && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            void submit();
          }}
        >
          <label>
            Message for the reviewer
            <textarea
              rows={3}
              maxLength={1000}
              value={message}
              disabled={busy}
              placeholder="Optional"
              onInput={(event) => setMessage(event.currentTarget.value)}
            />
          </label>
          <Button variant="primary" type="submit" disabled={busy}>
            Send for review
          </Button>
        </form>
      )}
      {can('bypassApproval') && (
        <details open={!change}>
          <summary>Go ahead without approval</summary>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              void run(async () => close({ value: await send(bypassHeader(reason)) }));
            }}
          >
            <label>
              Reason
              <Input
                required
                minLength={MIN_REASON}
                maxLength={200}
                value={reason}
                disabled={busy}
                onInput={(event) => setReason(event.currentTarget.value)}
              />
            </label>
            <p>The reason is kept in the audit log.</p>
            <Button variant="danger" type="submit" disabled={busy || reason.trim().length < MIN_REASON}>
              Make this change now
            </Button>
          </form>
        </details>
      )}
      {error && <p role="alert">{error}</p>}
    </Dialog>
  );
}
