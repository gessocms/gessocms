export const MAX_FIELDS = 30;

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
}

export const defaultSettings = (): FormSettings => ({
  allowedOrigins: [],
  maxSubmissions: 100000,
  turnstileSiteKey: '',
  turnstileConfigured: false,
  notifyEmail: '',
  notifyFrom: '',
  resendConfigured: false,
  smtpHost: '',
  smtpPort: null,
  smtpUsername: '',
  smtpConfigured: false,
});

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
