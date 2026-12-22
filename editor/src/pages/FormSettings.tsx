import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { settingsDraft, type FormSettings, type SettingsDraft } from './formsLogic';
import { keepsPassword } from './mailLogic';

/** Delivery, spam and retention settings of one form. Only owners get here. */
export function FormSettingsPanel({ title, saved, busy, save, cancel }: {
  title: string; saved: FormSettings; busy: boolean;
  save: (draft: SettingsDraft) => void;
  cancel: () => void;
}) {
  const [draft, setDraft] = useState(() => settingsDraft(saved));
  const set = (change: Partial<SettingsDraft>) => setDraft(old => ({ ...old, ...change }));
  const kept = keepsPassword(saved, draft);
  return <form class="site-forms-panel" onSubmit={event => {
    event.preventDefault();
    save(draft);
  }}>
    <h2>{title} settings</h2>
    <label>Allowed origins <textarea rows={3} value={draft.origins} onInput={event => set({ origins: event.currentTarget.value })}
      placeholder="https://www.example.com — one per line. The hosted form origin is always allowed." /></label>
    <label>Maximum submissions <Input type="number" min={1} max={1000000} value={draft.maxSubmissions}
      onInput={event => set({ maxSubmissions: event.currentTarget.value })} /></label>
    <label>Delete responses after (days) <Input type="number" min={1} max={3650} value={draft.retentionDays}
      placeholder="Keep until deleted" onInput={event => set({ retentionDays: event.currentTarget.value })} /></label>
    <label>Turnstile site key <Input value={draft.turnstileSiteKey} maxLength={120} autocomplete="off"
      onInput={event => set({ turnstileSiteKey: event.currentTarget.value })} /></label>
    <label>Turnstile secret {saved.turnstileConfigured ? '(saved)' : ''} <Input type="password" value={draft.turnstileSecret} maxLength={256}
      onInput={event => set({ turnstileSecret: event.currentTarget.value })} autocomplete="new-password" /></label>
    <label>Notify email <Input type="email" value={draft.notifyEmail} onInput={event => set({ notifyEmail: event.currentTarget.value })} /></label>
    <label>From address <Input type="email" value={draft.notifyFrom} onInput={event => set({ notifyFrom: event.currentTarget.value })} /></label>
    <label>Resend API key {saved.resendConfigured ? '(saved)' : ''} <Input type="password" value={draft.resendApiKey} maxLength={256}
      onInput={event => set({ resendApiKey: event.currentTarget.value })} autocomplete="new-password" /></label>
    {saved.resendConfigured && <label class="site-forms-checkbox"><input type="checkbox" checked={draft.clearResendApiKey}
      onChange={event => set({ clearResendApiKey: event.currentTarget.checked })} /> Remove the saved Resend key</label>}
    <label>SMTP host <Input value={draft.smtpHost} onInput={event => set({ smtpHost: event.currentTarget.value })} /></label>
    <label>SMTP port <Input type="number" min={1} max={65535} value={draft.smtpPort} placeholder="587"
      onInput={event => set({ smtpPort: event.currentTarget.value })} /></label>
    <label>SMTP username <Input value={draft.smtpUsername} autocomplete="off" onInput={event => set({ smtpUsername: event.currentTarget.value })} /></label>
    <label>SMTP password {kept ? '(saved)' : ''} <Input type="password" value={draft.smtpPassword} maxLength={256}
      onInput={event => set({ smtpPassword: event.currentTarget.value })} autocomplete="new-password" /></label>
    {saved.smtpConfigured && !kept && !draft.smtpPassword &&
      <p>The saved password belongs to the previous server and account. Enter it again.</p>}
    <div class="site-forms-actions">
      <Button disabled={busy} onClick={cancel}>Cancel</Button>
      <Button disabled={busy} variant="primary" type="submit">Save settings</Button>
    </div>
  </form>;
}
