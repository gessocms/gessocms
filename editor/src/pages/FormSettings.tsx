import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { settingsDraft, type FormSettings, type SettingsDraft } from './formsLogic';
import { keepsPassword } from './mailLogic';
import { t } from '../words';

/** Delivery, spam and retention settings of one form. Only owners get here. */
export function FormSettingsPanel({ title, saved, save, close }: {
  title: string; saved: FormSettings;
  save: (draft: SettingsDraft) => Promise<void>;
  close: () => void;
}) {
  const [draft, setDraft] = useState(() => settingsDraft(saved));
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors({ allowedOrigins: 'origins' });
  const { mayClose } = useUnsaved(differs(draft, settingsDraft(saved)));
  const set = (change: Partial<SettingsDraft>) => {
    errors.clear();
    setDraft(old => ({ ...old, ...change }));
  };
  const kept = keepsPassword(saved, draft);
  return <form class="site-forms-panel" onSubmit={async event => {
    event.preventDefault();
    setBusy(true);
    errors.clear();
    try {
      await save(draft);
    } catch (cause) {
      errors.fail(cause);
    }
    setBusy(false);
  }}>
    <h2>{t('pages.FormSettings.settings', { title })}</h2>
    <label>{t('pages.FormSettings.allowed_origins')} <textarea class="g-input" rows={3} value={draft.origins} onInput={event => set({ origins: event.currentTarget.value })}
      placeholder={t('pages.FormSettings.httpswwwexamplecom_one_per_line_the')} {...errors.at('origins')} />{errors.note('origins')}</label>
    <label>{t('pages.FormSettings.maximum_submissions')} <Input type="number" min={1} max={1000000} value={draft.maxSubmissions}
      onInput={event => set({ maxSubmissions: event.currentTarget.value })} {...errors.at('maxSubmissions')} />{errors.note('maxSubmissions')}</label>
    <label>{t('pages.FormSettings.delete_responses_after_days')} <Input type="number" min={1} max={3650} value={draft.retentionDays}
      placeholder={t('pages.FormSettings.keep_until_deleted')} onInput={event => set({ retentionDays: event.currentTarget.value })} {...errors.at('retentionDays')} />{errors.note('retentionDays')}</label>
    <label>{t('pages.FormSettings.turnstile_site_key')} <Input value={draft.turnstileSiteKey} maxLength={120} autocomplete="off"
      onInput={event => set({ turnstileSiteKey: event.currentTarget.value })} {...errors.at('turnstileSiteKey')} />{errors.note('turnstileSiteKey')}</label>
    <label>{t('pages.FormSettings.turnstile_secret')} {saved.turnstileConfigured ? t('pages.FormSettings.saved') : ''} <Input type="password" value={draft.turnstileSecret} maxLength={256}
      onInput={event => set({ turnstileSecret: event.currentTarget.value })} autocomplete="new-password" {...errors.at('turnstileSecret')} />{errors.note('turnstileSecret')}</label>
    <label>{t('pages.FormSettings.notify_email')} <Input type="email" value={draft.notifyEmail} onInput={event => set({ notifyEmail: event.currentTarget.value })} {...errors.at('notifyEmail')} />{errors.note('notifyEmail')}</label>
    <label>{t('pages.FormSettings.from_address')} <Input type="email" value={draft.notifyFrom} onInput={event => set({ notifyFrom: event.currentTarget.value })} {...errors.at('notifyFrom')} />{errors.note('notifyFrom')}</label>
    <label>{t('pages.FormSettings.resend_api_key')} {saved.resendConfigured ? t('pages.FormSettings.saved') : ''} <Input type="password" value={draft.resendApiKey} maxLength={256}
      onInput={event => set({ resendApiKey: event.currentTarget.value })} autocomplete="new-password" {...errors.at('resendApiKey')} />{errors.note('resendApiKey')}</label>
    {saved.resendConfigured && <label class="site-forms-checkbox"><input type="checkbox" checked={draft.clearResendApiKey}
      onChange={event => set({ clearResendApiKey: event.currentTarget.checked })} /> {t('pages.FormSettings.remove_the_saved_resend_key')}</label>}
    <label>{t('pages.FormSettings.smtp_host')} <Input value={draft.smtpHost} onInput={event => set({ smtpHost: event.currentTarget.value })} {...errors.at('smtpHost')} />{errors.note('smtpHost')}</label>
    <label>{t('pages.FormSettings.smtp_port')} <Input type="number" min={1} max={65535} value={draft.smtpPort} placeholder="587"
      onInput={event => set({ smtpPort: event.currentTarget.value })} {...errors.at('smtpPort')} />{errors.note('smtpPort')}</label>
    <label>{t('pages.FormSettings.smtp_username')} <Input value={draft.smtpUsername} autocomplete="off" onInput={event => set({ smtpUsername: event.currentTarget.value })} {...errors.at('smtpUsername')} />{errors.note('smtpUsername')}</label>
    <label>{t('pages.FormSettings.smtp_password')} {kept ? t('pages.FormSettings.saved') : ''} <Input type="password" value={draft.smtpPassword} maxLength={256}
      onInput={event => set({ smtpPassword: event.currentTarget.value })} autocomplete="new-password" {...errors.at('smtpPassword')} />{errors.note('smtpPassword')}</label>
    {saved.smtpConfigured && !kept && !draft.smtpPassword &&
      <p>{t('pages.FormSettings.the_saved_password_belongs_to')}</p>}
    <div class="site-forms-actions">
      <Button disabled={busy} onClick={() => { if (mayClose()) close(); }}>{t('pages.FormSettings.cancel')}</Button>
      <Button disabled={busy} variant="primary" type="submit">{t('pages.FormSettings.save_settings')}</Button>
      {errors.rest()}
    </div>
  </form>;
}
