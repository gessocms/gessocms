/** What a change for many says, in words, for its name and for the list of them. */
import { valueText, type Field, type Value } from '../collections/model';
import { momentIn } from '../ui/time';
import { t } from '../words';
import type { Act } from './model';

const LONG = 60;
const cut = (text: string, at = LONG) => (text.length > at ? text.slice(0, at - 1).trimEnd() + '…' : text);

/** `+1 555 7777`. Empty for what has no words, such as a picture. */
export const textOf = (field: Field | undefined, value: Value | null | undefined): string => (field && value !== null && value !== undefined ? valueText(field, value) : '');

/** `Phone: +1 555 7777`. `service` is the name of the one whose price it is. */
export function named(act: Act, fields: Field[], service = ''): string {
  if (act.does === 'same') return t('locations.ChangeForm.same');
  if (act.does === 'section') return cut(act.section.title || act.section.text || act.section.label || '') || t('locations.ChangeForm.section');
  if (act.does === 'price') return act.price ? t('locations.say.is', { what: service, value: cut(act.price) }) : t('locations.ChangeForm.named', { what: service });
  const field = fields.find(({ key }) => key === act.field);
  const value = cut(textOf(field, act.value));
  const what = field?.name ?? act.field;
  return value ? t('locations.say.is', { what, value }) : t('locations.ChangeForm.named', { what });
}

/** All of what it says, for somebody who wants to read it again. */
export function said(act: Act, fields: Field[]): string[] {
  if (act.does === 'same') return [];
  if (act.does === 'price') return [t('locations.say.price', { value: act.price })];
  if (act.does === 'section') {
    const { title, text, label, href } = act.section;
    return [title, text, label && href ? `${label} (${href})` : label].filter((line): line is string => !!line);
  }
  const field = fields.find(({ key }) => key === act.field);
  const value = textOf(field, act.value);
  const what = field?.name ?? act.field;
  return [value ? t('locations.say.is', { what, value }) : t('locations.say.empty', { what })];
}

const utc = momentIn('UTC');
/** `2027-01-31T09:00` on the clock of each location, as people read it. */
export const clock = (local: string): string => {
  const at = Date.parse(local.slice(0, 16) + 'Z');
  return Number.isNaN(at) ? local : utc(at);
};

const byNumber = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
/** Austin 2 before Austin 10. */
export const byName = <T extends { name: string }>(all: readonly T[]): T[] => [...all].sort((a, b) => byNumber.compare(a.name, b.name));
