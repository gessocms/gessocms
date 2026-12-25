/** Fields of a page in words. */
import { kindLabel } from '../canvas/kinds';
import { t } from '../words';

/** `style.mobile:font-size` reads as "font size (mobile)". */
export function fieldLabel(field: string): string {
  if (field === 'block') return t('api.fieldLabels.position');
  if (field === 'binding') return t('api.fieldLabels.collection');
  const [, device, name] = /^(?:style\.)?(?:(tablet|mobile):)?(.*)$/.exec(field)!;
  if (name === 'own') return t('api.pageEdits.own_words');
  if (name === 'shared') return t('api.fieldLabels.what_its_pages_may_change');
  if (name === 'variants') return 'looks';
  if (name === 'variant') return 'look';
  return name.replaceAll('-', ' ').replace(/^(hover|focus):(.*)/, '$2 ($1)') + (device ? ` (${device})` : '');
}

/** What the two edits have in common, as in "Paragraph text" or "Heading font size (mobile)". */
export function overlapLabel(kind: string, field: string): string {
  const name = t('api.fieldLabels.of_a_block', { block: kind === 'text' ? t('api.fieldLabels.paragraph') : kindLabel(kind), field: fieldLabel(field) });
  return name[0].toUpperCase() + name.slice(1);
}
