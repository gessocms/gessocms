export const MAX_FIELDS = 30;
/** Most responses one request deletes. */
const MAX_BULK_DELETE = 500;
const DEFAULT_CAP = 100000;

export type Kind = 'text' | 'email' | 'textarea' | 'select' | 'checkbox' | 'tel' | 'url' | 'number';

export const KIND_OPTIONS: { value: Kind; label: string }[] = [
  { value: 'text', label: 'Short answer' },
  { value: 'email', label: 'Email' },
  { value: 'textarea', label: 'Long answer' },
  { value: 'select', label: 'Dropdown' },
  { value: 'checkbox', label: 'Checkbox' },
  { value: 'tel', label: 'Phone' },
  { value: 'url', label: 'URL' },
  { value: 'number', label: 'Number' },
];

export interface Field {
  label: string;
  kind: Kind;
  required: boolean;
  options?: string[];
}

export interface FormSettings {
  allowedOrigins: string[];
  maxSubmissions: number;
  turnstileSiteKey: string;
  turnstileConfigured: boolean;
  notifyEmail: string;
  notifyFrom: string;
  resendConfigured: boolean;
  smtpHost: string;
  smtpPort: number | null;
  smtpUsername: string;
  smtpConfigured: boolean;
  /** Days after which a response is deleted. Null keeps them. */
  retentionDays: number | null;
}

/** What the settings form holds. Secrets start empty: the server never sends them. */
export interface SettingsDraft {
  origins: string;
  maxSubmissions: string;
  retentionDays: string;
  turnstileSiteKey: string;
  turnstileSecret: string;
  notifyEmail: string;
  notifyFrom: string;
  resendApiKey: string;
  clearResendApiKey: boolean;
  smtpHost: string;
  smtpPort: string;
  smtpUsername: string;
  smtpPassword: string;
}

export const settingsDraft = (saved: FormSettings): SettingsDraft => ({
  origins: saved.allowedOrigins.join('\n'),
  maxSubmissions: String(saved.maxSubmissions),
  retentionDays: saved.retentionDays === null ? '' : String(saved.retentionDays),
  turnstileSiteKey: saved.turnstileSiteKey,
  turnstileSecret: '',
  notifyEmail: saved.notifyEmail,
  notifyFrom: saved.notifyFrom,
  resendApiKey: '',
  clearResendApiKey: false,
  smtpHost: saved.smtpHost,
  smtpPort: saved.smtpPort === null ? '' : String(saved.smtpPort),
  smtpUsername: saved.smtpUsername,
  smtpPassword: '',
});

/** Body of a settings change. A secret is sent only when somebody typed a new one. */
export function settingsPayload(draft: SettingsDraft): Record<string, unknown> {
  const body: Record<string, unknown> = {
    allowedOrigins: parseOptions(draft.origins),
    maxSubmissions: Number(draft.maxSubmissions) || DEFAULT_CAP,
    // Zero keeps responses until somebody deletes them.
    retentionDays: Number(draft.retentionDays) || 0,
    turnstileSiteKey: draft.turnstileSiteKey,
    notifyEmail: draft.notifyEmail,
    notifyFrom: draft.notifyFrom,
    smtpHost: draft.smtpHost,
    smtpUsername: draft.smtpUsername,
  };
  if (draft.smtpPort) body.smtpPort = Number(draft.smtpPort);
  if (draft.turnstileSecret) body.turnstileSecret = draft.turnstileSecret;
  if (draft.resendApiKey) body.resendApiKey = draft.resendApiKey;
  else if (draft.clearResendApiKey) body.clearResendApiKey = true;
  if (draft.smtpPassword) body.smtpPassword = draft.smtpPassword;
  return body;
}

export type Removal = { ids: number[] } | { all: true };

/** The requests that delete these responses. */
export function deletionBatches(which: Removal): Removal[] {
  if ('all' in which) return [which];
  const batches: Removal[] = [];
  for (let at = 0; at < which.ids.length; at += MAX_BULK_DELETE) {
    batches.push({ ids: which.ids.slice(at, at + MAX_BULK_DELETE) });
  }
  return batches;
}

export function csvUrl(formId: string): string {
  return '/api/editor/forms/' + encodeURIComponent(formId) + '/submissions.csv';
}

export function parseOptions(raw: string): string[] {
  return raw.split('\n').map((line) => line.trim()).filter(Boolean).slice(0, 30);
}

export function fieldPayload(field: Field): Field {
  const payload: Field = { label: field.label, kind: field.kind, required: field.required };
  if (field.kind === 'select') payload.options = field.options ?? [];
  return payload;
}
