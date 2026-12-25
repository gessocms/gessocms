export interface MailView {
  enabled: boolean;
  /** Whether the mail of the whole server is used, and from which address it comes. */
  fromServer: boolean;
  server: { from: string } | null;
  from: string;
  resendConfigured: boolean;
  smtpHost: string;
  smtpPort: number | null;
  smtpUsername: string;
  smtpConfigured: boolean;
  waiting: number;
  failures: { recipient: string; subject: string; error: string | null; createdAt: number }[];
}

export interface MailDraft {
  enabled: boolean;
  from: string;
  method: 'server' | 'smtp' | 'resend';
  resendApiKey: string;
  smtpHost: string;
  smtpPort: string;
  smtpUsername: string;
  smtpPassword: string;
}

export const mailDraft = (view: MailView): MailDraft => ({
  enabled: view.enabled || view.fromServer,
  from: view.from,
  method: view.fromServer || (view.server && !view.enabled && !view.smtpHost && !view.resendConfigured) ? 'server' : view.resendConfigured && !view.smtpHost ? 'resend' : 'smtp',
  resendApiKey: '',
  smtpHost: view.smtpHost,
  smtpPort: view.smtpPort === null ? '' : String(view.smtpPort),
  smtpUsername: view.smtpUsername,
  smtpPassword: '',
});

const DEFAULT_PORT = 587;
const portOf = (port: string | number | null) => Number(port) || DEFAULT_PORT;

/** Whether the saved SMTP password still applies: it belongs to one account on one server. */
export function keepsPassword(
  saved: { smtpHost: string; smtpPort: number | null; smtpUsername: string; smtpConfigured: boolean },
  draft: Pick<MailDraft, 'smtpHost' | 'smtpPort' | 'smtpUsername'>,
): boolean {
  return (
    saved.smtpConfigured &&
    draft.smtpHost.trim().toLowerCase() === saved.smtpHost.trim().toLowerCase() &&
    draft.smtpUsername.trim() === saved.smtpUsername.trim() &&
    portOf(draft.smtpPort) === portOf(saved.smtpPort)
  );
}

/** Body for `PUT /mail`. Secrets are sent only when typed; the method not chosen is cleared. */
export function mailPayload(draft: MailDraft): Record<string, unknown> {
  // What was entered for the site stays, for when it is wanted again.
  if (draft.method === 'server') return { enabled: false, fromServer: draft.enabled };
  const body: Record<string, unknown> = { enabled: draft.enabled, from: draft.from.trim(), fromServer: false };
  if (draft.method === 'resend') {
    if (draft.resendApiKey) body.resendApiKey = draft.resendApiKey;
    return { ...body, smtpHost: '', smtpUsername: '', clearSmtpPassword: true };
  }
  body.smtpHost = draft.smtpHost.trim();
  body.smtpUsername = draft.smtpUsername.trim();
  if (draft.smtpPort) body.smtpPort = Number(draft.smtpPort);
  if (draft.smtpPassword) body.smtpPassword = draft.smtpPassword;
  body.clearResendApiKey = true;
  return body;
}
