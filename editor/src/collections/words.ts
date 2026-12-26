/** Two states of an item in words: for conflicts, versions and reviews. */
import type { Detail } from '../versions/describe';
import { isEmpty, momentText, NO_NAMES, same, valueText, type Content, type Field, type Names, type Value } from './model';
import { PUBLISHED_AT, SEO, SLUG, valueOf } from './wire';
import { t } from '../words';

const SEARCH: Record<string, string> = {
  title: t('collections.words.search_title'),
  description: t('collections.words.search_description'),
  canonical: t('collections.words.original_address'),
  noindex: t('collections.words.hidden_from_search_engines'),
  social_title: t('collections.words.social_title'),
  social_description: t('collections.words.social_description'),
  social_image: t('collections.words.social_image'),
  published_at: t('collections.words.publication_date'),
};

export function propName(fields: readonly Field[], prop: string): string {
  if (prop === SLUG) return t('collections.words.address');
  if (prop.startsWith(SEO)) return SEARCH[prop.slice(SEO.length)] ?? prop;
  // The server says `slug` where the form says `$slug`.
  return fields.find((f) => f.key === prop)?.name ?? (SLUG === '$' + prop ? t('collections.words.address') : prop);
}

export function propText(fields: readonly Field[], prop: string, value: Value | undefined, names: Names = NO_NAMES): string {
  const field = fields.find((f) => f.key === prop);
  if (field) return valueText(field, value, names);
  if (isEmpty(value)) return '';
  if (prop === PUBLISHED_AT) return momentText(String(value));
  return typeof value === 'boolean' ? (value ? t('collections.words.yes') : t('collections.words.no')) : String(value);
}

/** Everything there is to read, in the order of the form, whether it differs or not. */
export function wholeItem(fields: readonly Field[], before: Content, after: Content, names: Names = NO_NAMES): Detail[] {
  const differ = new Map(describeItem(fields, before, after, names).map((detail) => [detail.what, detail]));
  return fields.flatMap((field): Detail[] => {
    const found = differ.get(field.name);
    if (found) return [found];
    const value = valueOf(after, field.key);
    const src = field.type === 'image' ? names.media.get(String(value))?.src : undefined;
    const text = src ?? propText(fields, field.key, value, names);
    return text ? [{ what: field.name, before: text, after: text, image: !!src }] : [];
  }).concat([...differ.values()].filter(({ what }) => !fields.some((field) => field.name === what)));
}

/** Everything that differs, in the order of the form. */
export const describeItem = (fields: readonly Field[], before: Content, after: Content, names?: Names): Detail[] =>
  fieldsThatDiffer(fields, before, after, names).map(([, detail]) => detail);

/** The same, each with the key of its field. */
export function fieldsThatDiffer(fields: readonly Field[], before: Content, after: Content, names: Names = NO_NAMES): [string, Detail][] {
  const props = [SLUG, ...fields.map((f) => f.key), ...Object.keys(SEARCH).map((key) => SEO + key)];
  const out: [string, Detail][] = [];
  for (const prop of props) {
    const [a, b] = [valueOf(before, prop), valueOf(after, prop)];
    if (same(isEmpty(a) || a === false ? null : a, isEmpty(b) || b === false ? null : b)) continue;
    const type = fields.find((f) => f.key === prop)?.type;
    const what = propName(fields, prop);
    if (type === 'image') {
      const src = (id: Value | undefined) => names.media.get(String(id))?.src ?? '';
      if (src(a) || src(b)) {
        out.push([prop, { what, before: src(a), after: src(b), image: true }]);
        continue;
      }
    }
    const [from, to] = [propText(fields, prop, a, names), propText(fields, prop, b, names)];
    out.push([prop, from !== to ? { what, before: from, after: to } : { what, before: t('collections.words.as_it_was'), after: t('collections.words.changed_with_the_same_words') }]);
  }
  return out;
}
