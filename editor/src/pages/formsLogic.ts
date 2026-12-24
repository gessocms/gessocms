import type { Field } from './formFields';

export const MAX_FIELDS = 30;
/** Most responses one request deletes. */
const MAX_BULK_DELETE = 500;
const DEFAULT_CAP = 100000;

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

/** A message in one line: who sent it, what it says, and the address for an answer. */
export function summaryOf(fields: Field[], answers: string[]): { who: string; text: string; mail: string } {
  const of = (kind: Field['kind']) => fields.findIndex((field, i) => field.kind === kind && !!answers[i]?.trim());
  const mail = of('email');
  const named = fields.findIndex((field, i) => field.kind === 'text' && /name/i.test(field.label) && !!answers[i]?.trim());
  const first = answers.findIndex((answer, i) => !!answer.trim() && fields[i]?.kind !== 'textarea');
  const who = [named, mail, first].find((i) => i >= 0) ?? answers.findIndex((answer) => !!answer.trim());
  const long = of('textarea');
  const rest = long >= 0 && long !== who ? answers[long] : answers.filter((answer, i) => i !== who && !!answer.trim()).join(' · ');
  return { who: answers[who] ?? '–', text: rest.replace(/\s+/g, ' ').trim(), mail: mail < 0 ? '' : answers[mail].trim() };
}
