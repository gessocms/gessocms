import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Input, Select, Table } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { keepsPassword, mailDraft, mailPayload, type MailDraft, type MailView } from './mailLogic';
import { readable } from '../ui/time';
import { LoadError } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { t } from '../words';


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
    return failed ? <LoadError retry={() => void load()}>{t('pages.Mail.failed')}</LoadError> : <Skeleton label={t('pages.Mail.loading_mail_settings')} lines={6} />;
  }
  const set = (change: Partial<MailDraft>) => {
    setNotice('');
    errors.clear();
    setDraft({ ...draft, ...change });
  };
  const kept = keepsPassword(view, draft);
  const ready = view.fromServer || view.resendConfigured || !!view.smtpHost;
  return (
    <section class="settings-panel">
      <p class="screen-about">{t('pages.Mail.email_about_reviews_comments_mentions')}</p>
      <form
        class="settings-card"
        onSubmit={(event) => {
          event.preventDefault();
          void run(async () => {
            show(await request<MailView>(path, { method: 'PUT', body: mailPayload(draft) }));
            setNotice(t('pages.Mail.mail_settings_saved'));
          });
        }}
      >
        <h2>{t('pages.Mail.mail_server')}</h2>
        <label class="check">
          <input
            type="checkbox"
            checked={draft.enabled}
            onChange={(event) => set({ enabled: event.currentTarget.checked })}
          />{' '}
          {t('pages.Mail.send_email_notifications')}
        </label>
        <label>
          {t('pages.Mail.send_with')}
          <Select
            value={draft.method}
            onChange={(event) => set({ method: event.currentTarget.value as MailDraft['method'] })}
          >
            {view.server && <option value="server">{t('pages.Mail.the_mail_of_this_server')}</option>}
            <option value="smtp">{t('pages.Mail.smtp_server')}</option>
            <option value="resend">{t('pages.Mail.resend')}</option>
          </Select>
          {draft.method === 'server' && view.server && <small>{t('pages.Mail.mail_comes_from', { from: view.server.from })}</small>}
        </label>
        {draft.method !== 'server' && <label>
          {t('pages.Mail.from_address')}
          <Input
            type="email"
            required={draft.enabled}
            value={draft.from}
            onInput={(event) => set({ from: event.currentTarget.value })}
            {...errors.at('from')}
          />
          {errors.note('from')}
        </label>}
        {draft.method === 'server' ? null : draft.method === 'resend' ? (
          <label>
            {t('pages.Mail.resend_api_key')} {view.resendConfigured && t('pages.Mail.saved')}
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
              {t('pages.Mail.host')}
              <Input
                required={draft.enabled}
                value={draft.smtpHost}
                onInput={(event) => set({ smtpHost: event.currentTarget.value })}
                {...errors.at('smtpHost')}
              />
              {errors.note('smtpHost')}
            </label>
            <label>
              {t('pages.Mail.port')}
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
              {t('pages.Mail.username')}
              <Input
                autocomplete="off"
                value={draft.smtpUsername}
                onInput={(event) => set({ smtpUsername: event.currentTarget.value })}
                {...errors.at('smtpUsername')}
              />
              {errors.note('smtpUsername')}
            </label>
            <label>
              {t('pages.Mail.password')} {kept && t('pages.Mail.saved')}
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
              <p>{t('pages.Mail.the_saved_password_belongs_to')}</p>
            )}
          </>
        )}
        <div class="settings-actions">
          <Button variant="primary" type="submit" disabled={busy || !dirty}>
            {t('pages.Mail.save_changes')}
          </Button>
          <Button
            disabled={busy || dirty || !ready}
            onClick={() =>
              void run(async () => {
                const result = await request<{ sent: boolean; to: string; error?: string }>(path + '/test', {
                  method: 'POST',
                });
                if (!result.sent) throw new Error(t('pages.Mail.the_test_mail_to', { to: result.to, error: result.error }));
                setNotice(t('pages.Mail.a_test_mail_was_sent', { to: result.to }));
              })
            }
          >
            {t('pages.Mail.send_a_test_to_me')}
          </Button>
          {errors.rest()}
          {notice && <span role="status">{notice}</span>}
        </div>
      </form>
      {(view.waiting > 0 || view.failures.length > 0) && (
        <section class="settings-card">
          <h2>{t('pages.Mail.delivery')}</h2>
          {view.waiting > 0 && (
            <p>
              {t('pages.Mail.waiting_a_failed_mail_is', { waiting: view.waiting, value: view.waiting === 1 ? t('pages.Mail.mail_is') : t('pages.Mail.mails_are') })}
            </p>
          )}
          {view.failures.length > 0 && (
            <Table caption={t('pages.Mail.mails_that_could_not_be')}>
              <thead>
                <tr>
                  <th scope="col">{t('pages.Mail.when')}</th>
                  <th scope="col">{t('pages.Mail.to')}</th>
                  <th scope="col">{t('pages.Mail.subject')}</th>
                  <th scope="col">{t('pages.Mail.problem')}</th>
                </tr>
              </thead>
              <tbody>
                {view.failures.map((failure) => (
                  <tr key={failure.recipient + failure.createdAt + failure.subject}>
                    <td>{readable(failure.createdAt)}</td>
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
