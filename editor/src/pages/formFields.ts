/** What a hosted form asks. Apart from the form screens, a review request shows it too. */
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
