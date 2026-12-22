import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Input, Select, Table } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { keepsPassword, mailDraft, mailPayload, type MailDraft, type MailView } from './mailLogic';

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** How the site sends email to its team. */
export function Mail({ siteId }: { siteId: string }) {
  const path = '/sites/' + encodeURIComponent(siteId) + '/mail';
  const [view, setView] = useState<MailView>();
  const [draft, setDraft] = useState<MailDraft>();
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const errors = useFieldErrors({ notifyFrom: 'from' });
  const dirty = !!view && !!draft && differs(draft, mailDraft(view));
  useUnsaved(dirty);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    errors.clear();
    setNotice('');
    try {
      await action();
    } catch (cause) {
      errors.fail(cause);
    } finally {
      setBusy(false);
    }
  }
  function show(next: MailView) {
    setView(next);
    setDraft(mailDraft(next));
  }
  const load = () => run(async () => show(await request<MailView>(path)));
  useEffect(() => void load(), [path]);

  if (!view || !draft) {
    const failed = errors.rest();
    return failed ? (
      <p>
        {failed} <Button onClick={() => void load()}>Retry</Button>
      </p>
    ) : (
      <p role="status">Loading mail settings…</p>
    );
  }
  const set = (change: Partial<MailDraft>) => {
    setNotice('');
    errors.clear();
    setDraft({ ...draft, ...change });
  };
  const kept = keepsPassword(view, draft);
  const ready = view.resendConfigured || !!view.smtpHost;
  return (
    <section class="settings-panel">
      <header class="settings-toolbar">
        <p>
          Email about reviews, comments, mentions, scheduled pages and form responses. Everyone chooses in their
          account what they receive.
        </p>
      </header>
      <form
        class="settings-card"
        onSubmit={(event) => {
          event.preventDefault();
          void run(async () => {
            show(await request<MailView>(path, { method: 'PUT', body: mailPayload(draft) }));
            setNotice('Mail settings saved.');
          });
        }}
      >
        <h2>Mail server</h2>
        <div class="settings-events">
          <label>
            <input
              type="checkbox"
              checked={draft.enabled}
              onChange={(event) => set({ enabled: event.currentTarget.checked })}
            />{' '}
            Send email notifications
          </label>
        </div>
        <label>
          From address
          <Input
            type="email"
            required={draft.enabled}
            value={draft.from}
            onInput={(event) => set({ from: event.currentTarget.value })}
            {...errors.at('from')}
          />
          {errors.note('from')}
        </label>
        <label>
          Send with
          <Select
            value={draft.method}
            onChange={(event) => set({ method: event.currentTarget.value === 'resend' ? 'resend' : 'smtp' })}
          >
            <option value="smtp">SMTP server</option>
            <option value="resend">Resend</option>
          </Select>
        </label>
        {draft.method === 'resend' ? (
          <label>
            Resend API key {view.resendConfigured && '(saved)'}
            <Input
              type="password"
              maxLength={256}
              autocomplete="new-password"
              required={draft.enabled && !view.resendConfigured}
              value={draft.resendApiKey}
              onInput={(event) => set({ resendApiKey: event.currentTarget.value })}
              {...errors.at('resendApiKey')}
            />
            {errors.note('resendApiKey')}
          </label>
        ) : (
          <>
            <label>
              Host
              <Input
                required={draft.enabled}
                value={draft.smtpHost}
                onInput={(event) => set({ smtpHost: event.currentTarget.value })}
                {...errors.at('smtpHost')}
              />
              {errors.note('smtpHost')}
            </label>
            <label>
              Port
              <Input
                type="number"
                min={1}
                max={65535}
                placeholder="587"
                value={draft.smtpPort}
                onInput={(event) => set({ smtpPort: event.currentTarget.value })}
                {...errors.at('smtpPort')}
              />
              {errors.note('smtpPort')}
            </label>
            <label>
              Username
              <Input
                autocomplete="off"
                value={draft.smtpUsername}
                onInput={(event) => set({ smtpUsername: event.currentTarget.value })}
                {...errors.at('smtpUsername')}
              />
              {errors.note('smtpUsername')}
            </label>
            <label>
              Password {kept && '(saved)'}
              <Input
                type="password"
                maxLength={256}
                autocomplete="new-password"
                value={draft.smtpPassword}
                onInput={(event) => set({ smtpPassword: event.currentTarget.value })}
                {...errors.at('smtpPassword')}
              />
              {errors.note('smtpPassword')}
            </label>
            {view.smtpConfigured && !kept && !draft.smtpPassword && (
              <p>The saved password belongs to the previous server and account. Enter it again.</p>
            )}
          </>
        )}
        <div class="settings-actions">
          <Button variant="primary" type="submit" disabled={busy || !dirty}>
            Save changes
          </Button>
          <Button
            disabled={busy || dirty || !ready}
            onClick={() =>
              void run(async () => {
                const result = await request<{ sent: boolean; to: string; error?: string }>(path + '/test', {
                  method: 'POST',
                });
                if (!result.sent) throw new Error('The test mail to ' + result.to + ' failed: ' + result.error);
                setNotice('A test mail was sent to ' + result.to + '.');
              })
            }
          >
            Send a test to me
          </Button>
          {errors.rest()}
          {notice && <span role="status">{notice}</span>}
        </div>
      </form>
      {(view.waiting > 0 || view.failures.length > 0) && (
        <section class="settings-card">
          <h2>Delivery</h2>
          {view.waiting > 0 && (
            <p>
              {view.waiting} {view.waiting === 1 ? 'mail is' : 'mails are'} waiting. A failed mail is tried again for
              about nine hours.
            </p>
          )}
          {view.failures.length > 0 && (
            <Table caption="Mails that could not be sent">
              <thead>
                <tr>
                  <th scope="col">When</th>
                  <th scope="col">To</th>
                  <th scope="col">Subject</th>
                  <th scope="col">Problem</th>
                </tr>
              </thead>
              <tbody>
                {view.failures.map((failure) => (
                  <tr key={failure.recipient + failure.createdAt + failure.subject}>
                    <td>{when(failure.createdAt)}</td>
                    <td>{failure.recipient}</td>
                    <td>{failure.subject}</td>
                    <td>{failure.error}</td>
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
        </section>
      )}
    </section>
  );
}
