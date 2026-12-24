import { t } from '../words';

/** What a hosted form asks. Apart from the form screens, a review request shows it too. */
export type Kind = 'text' | 'email' | 'textarea' | 'select' | 'checkbox' | 'tel' | 'url' | 'number';

export const KIND_OPTIONS: { value: Kind; label: string }[] = [
  { value: 'text', label: t('pages.formFields.short_answer') },
  { value: 'email', label: t('pages.formFields.email') },
  { value: 'textarea', label: t('pages.formFields.long_answer') },
  { value: 'select', label: t('pages.formFields.dropdown') },
  { value: 'checkbox', label: t('pages.formFields.checkbox') },
  { value: 'tel', label: t('pages.formFields.phone') },
  { value: 'url', label: 'URL' },
  { value: 'number', label: t('pages.formFields.number') },
];

export interface Field {
  label: string;
  kind: Kind;
  required: boolean;
  options?: string[];
}
