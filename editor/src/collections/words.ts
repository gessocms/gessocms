/** Two states of an item in words: for conflicts, versions and reviews. */
import type { Detail } from '../versions/describe';
import { isEmpty, momentText, NO_NAMES, same, valueText, type Content, type Field, type Names, type Value } from './model';
import { PUBLISHED_AT, SEO, SLUG, valueOf } from './wire';

const SEARCH: Record<string, string> = {
  title: 'Search title',
  description: 'Search description',
  canonical: 'Original address',
  noindex: 'Hidden from search engines',
  social_title: 'Social title',
  social_description: 'Social description',
  social_image: 'Social image',
  published_at: 'Publication date',
};

export function propName(fields: readonly Field[], prop: string): string {
  if (prop === SLUG) return 'Address';
  if (prop.startsWith(SEO)) return SEARCH[prop.slice(SEO.length)] ?? prop;
  return fields.find((f) => f.key === prop)?.name ?? prop;
}

export function propText(fields: readonly Field[], prop: string, value: Value | undefined, names: Names = NO_NAMES): string {
  const field = fields.find((f) => f.key === prop);
  if (field) return valueText(field, value, names);
  if (isEmpty(value)) return '';
  if (prop === PUBLISHED_AT) return momentText(String(value));
  return typeof value === 'boolean' ? (value ? 'Yes' : 'No') : String(value);
}

/** Everything that differs, in the order of the form. */
export function describeItem(fields: readonly Field[], before: Content, after: Content, names: Names = NO_NAMES): Detail[] {
  const props = [SLUG, ...fields.map((f) => f.key), ...Object.keys(SEARCH).map((key) => SEO + key)];
  const out: Detail[] = [];
  for (const prop of props) {
    const [a, b] = [valueOf(before, prop), valueOf(after, prop)];
    if (same(isEmpty(a) || a === false ? null : a, isEmpty(b) || b === false ? null : b)) continue;
    const type = fields.find((f) => f.key === prop)?.type;
    const what = propName(fields, prop);
    if (type === 'image') {
      const src = (id: Value | undefined) => names.media.get(String(id))?.src ?? '';
      if (src(a) || src(b)) {
        out.push({ what, before: src(a), after: src(b), image: true });
        continue;
      }
    }
    const [from, to] = [propText(fields, prop, a, names), propText(fields, prop, b, names)];
    out.push(from !== to ? { what, before: from, after: to } : { what, before: 'As it was', after: 'Changed, with the same words' });
  }
  return out;
}
