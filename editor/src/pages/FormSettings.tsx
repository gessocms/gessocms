import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { settingsDraft, type FormSettings, type SettingsDraft } from './formsLogic';
import { keepsPassword } from './mailLogic';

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
      setBusy(false);
    }
  }}>
    <h2>{title} settings</h2>
    <label>Allowed origins <textarea class="g-input" rows={3} value={draft.origins} onInput={event => set({ origins: event.currentTarget.value })}
      placeholder="https://www.example.com — one per line. The hosted form origin is always allowed." {...errors.at('origins')} />{errors.note('origins')}</label>
    <label>Maximum submissions <Input type="number" min={1} max={1000000} value={draft.maxSubmissions}
      onInput={event => set({ maxSubmissions: event.currentTarget.value })} {...errors.at('maxSubmissions')} />{errors.note('maxSubmissions')}</label>
    <label>Delete responses after (days) <Input type="number" min={1} max={3650} value={draft.retentionDays}
      placeholder="Keep until deleted" onInput={event => set({ retentionDays: event.currentTarget.value })} {...errors.at('retentionDays')} />{errors.note('retentionDays')}</label>
    <label>Turnstile site key <Input value={draft.turnstileSiteKey} maxLength={120} autocomplete="off"
      onInput={event => set({ turnstileSiteKey: event.currentTarget.value })} {...errors.at('turnstileSiteKey')} />{errors.note('turnstileSiteKey')}</label>
    <label>Turnstile secret {saved.turnstileConfigured ? '(saved)' : ''} <Input type="password" value={draft.turnstileSecret} maxLength={256}
      onInput={event => set({ turnstileSecret: event.currentTarget.value })} autocomplete="new-password" {...errors.at('turnstileSecret')} />{errors.note('turnstileSecret')}</label>
    <label>Notify email <Input type="email" value={draft.notifyEmail} onInput={event => set({ notifyEmail: event.currentTarget.value })} {...errors.at('notifyEmail')} />{errors.note('notifyEmail')}</label>
    <label>From address <Input type="email" value={draft.notifyFrom} onInput={event => set({ notifyFrom: event.currentTarget.value })} {...errors.at('notifyFrom')} />{errors.note('notifyFrom')}</label>
    <label>Resend API key {saved.resendConfigured ? '(saved)' : ''} <Input type="password" value={draft.resendApiKey} maxLength={256}
      onInput={event => set({ resendApiKey: event.currentTarget.value })} autocomplete="new-password" {...errors.at('resendApiKey')} />{errors.note('resendApiKey')}</label>
    {saved.resendConfigured && <label class="site-forms-checkbox"><input type="checkbox" checked={draft.clearResendApiKey}
      onChange={event => set({ clearResendApiKey: event.currentTarget.checked })} /> Remove the saved Resend key</label>}
    <label>SMTP host <Input value={draft.smtpHost} onInput={event => set({ smtpHost: event.currentTarget.value })} {...errors.at('smtpHost')} />{errors.note('smtpHost')}</label>
    <label>SMTP port <Input type="number" min={1} max={65535} value={draft.smtpPort} placeholder="587"
      onInput={event => set({ smtpPort: event.currentTarget.value })} {...errors.at('smtpPort')} />{errors.note('smtpPort')}</label>
    <label>SMTP username <Input value={draft.smtpUsername} autocomplete="off" onInput={event => set({ smtpUsername: event.currentTarget.value })} {...errors.at('smtpUsername')} />{errors.note('smtpUsername')}</label>
    <label>SMTP password {kept ? '(saved)' : ''} <Input type="password" value={draft.smtpPassword} maxLength={256}
      onInput={event => set({ smtpPassword: event.currentTarget.value })} autocomplete="new-password" {...errors.at('smtpPassword')} />{errors.note('smtpPassword')}</label>
    {saved.smtpConfigured && !kept && !draft.smtpPassword &&
      <p>The saved password belongs to the previous server and account. Enter it again.</p>}
    <div class="site-forms-actions">
      <Button disabled={busy} onClick={() => { if (mayClose()) close(); }}>Cancel</Button>
      <Button disabled={busy} variant="primary" type="submit">Save settings</Button>
      {errors.rest()}
    </div>
  </form>;
}
