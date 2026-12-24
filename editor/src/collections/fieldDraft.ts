/** What the form of a field asks for, by type. The rules live in gesso-core/src/content/field.rs. */
import type { FieldInput } from './api';
import { CONVERSIONS, fieldKey, type Field, type FieldOptions, type FieldType, type SubField } from './model';
import { t } from '../words';

type Option = keyof FieldOptions;
const TAKES: Record<FieldType, Option[]> = {
  text: ['default', 'placeholder', 'min', 'max', 'pattern', 'unique'],
  longtext: ['default', 'placeholder', 'min', 'max', 'pattern', 'unique'],
  richtext: ['default', 'placeholder', 'min', 'max'],
  number: ['default', 'placeholder', 'min', 'max', 'unique'],
  date: ['default', 'unique'],
  datetime: ['default', 'unique'],
  bool: ['default'],
  select: ['default', 'options', 'multiple', 'placeholder', 'min', 'max'],
  image: ['default'],
  file: ['default'],
  gallery: ['default', 'min', 'max'],
  url: ['default', 'placeholder', 'pattern', 'unique'],
  email: ['default', 'placeholder', 'pattern', 'unique'],
  color: ['default', 'placeholder', 'unique'],
  ref: ['default', 'collection', 'unique'],
  multiref: ['default', 'collection', 'min', 'max'],
  repeater: ['fields', 'min', 'max'],
  json: ['default'],
};
/** Defaults that make sense to ask for. A default article or image is rather a mistake. */
const DEFAULTS: FieldType[] = ['text', 'longtext', 'number', 'date', 'datetime', 'bool', 'select', 'url', 'email', 'color'];

export function takes(type: FieldType, option: Option, inside = false): boolean {
  if (option === 'unique' && inside) return false;
  if (option === 'default' && !DEFAULTS.includes(type)) return false;
  return TAKES[type].includes(option);
}

/** What minimum and maximum count. */
export function limitNames(type: FieldType, multiple: boolean | undefined): [string, string] | null {
  if (!TAKES[type].includes('min')) return null;
  switch (type) {
    case 'number': return [t('collections.fieldDraft.lowest_value'), t('collections.fieldDraft.highest_value')];
    case 'text': case 'longtext': case 'richtext': return [t('collections.fieldDraft.shortest_in_characters'), t('collections.fieldDraft.longest_in_characters')];
    case 'select': return multiple ? [t('collections.fieldDraft.fewest_choices'), t('collections.fieldDraft.most_choices')] : null;
    case 'gallery': return [t('collections.fieldDraft.fewest_images'), t('collections.fieldDraft.most_images')];
    case 'repeater': return [t('collections.fieldDraft.fewest_rows'), t('collections.fieldDraft.most_rows')];
    default: return [t('collections.fieldDraft.fewest_items'), t('collections.fieldDraft.most_items')];
  }
}

export interface Draft {
  name: string;
  key: string;
  /** Nobody typed the key, so it follows the name. */
  auto: boolean;
  type: FieldType;
  required: boolean;
  help: string;
  options: FieldOptions;
}

export const newDraft = (type: FieldType): Draft => ({
  name: '', key: '', auto: true, type, required: false, help: '',
  options: type === 'select' ? { options: [{ value: '' }] } : type === 'repeater' ? { fields: [] } : {},
});
export const draftOf = ({ name, key, type, required, help, options }: Field | SubField): Draft => ({
  name, key, auto: false, type, required: !!required, help: help ?? '', options: structuredClone(options ?? {}),
});

/** Options that mean something for this type, without empty ones. */
export function cleanOptions(type: FieldType, options: FieldOptions, inside = false): FieldOptions {
  const out: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(options)) {
    // `localizable` is not in the form yet, and must not get lost.
    if (key !== 'localizable' && (!TAKES[type].includes(key as Option) || (key === 'unique' && inside))) continue;
    if (value === undefined || value === null || value === '' || value === false && key !== 'default') continue;
    out[key] = value;
  }
  if (type === 'select' && !out.multiple) {
    delete out.min;
    delete out.max;
  }
  const { options: choices, fields } = out as FieldOptions;
  if (choices) {
    out.options = choices
      .map(({ value, label }) => {
        const [v, l] = [value.trim(), label?.trim()];
        return l && l !== v ? { value: v || l, label: l } : { value: v };
      })
      .filter((c) => c.value);
  }
  if (fields) out.fields = fields.map((f) => ({ ...f, options: cleanOptions(f.type, f.options ?? {}, true) }));
  return out as FieldOptions;
}

export const keyOf = (draft: Draft) => (draft.auto ? fieldKey(draft.name) : draft.key.trim());

export function inputOf(draft: Draft): FieldInput {
  return {
    name: draft.name.trim(),
    ...(keyOf(draft) && { key: keyOf(draft) }),
    type: draft.type,
    required: draft.required,
    help: draft.help.trim(),
    options: cleanOptions(draft.type, draft.options),
  };
}

/** Another type keeps the settings that both have. */
export function retype(draft: Draft, type: FieldType): Draft {
  const kept = Object.fromEntries(Object.entries(draft.options).filter(([key]) => TAKES[type].includes(key as Option) && key !== 'default'));
  const options: FieldOptions = { ...newDraft(type).options, ...kept };
  if (type === 'number' || draft.type === 'number') {
    delete options.min;
    delete options.max;
  }
  return { ...draft, type, options };
}

/** Its type and what it can become. */
export const typesFor = (type: FieldType): FieldType[] => [type, ...(CONVERSIONS[type] ?? [])];

/** What a change of the type does to the values, before the server has counted them. */
export function conversionNote(from: FieldType, to: FieldType): string {
  if (from === to) return '';
  const pair = `${from}>${to}`;
  const notes: Record<string, string> = {
    'richtext>text': t('collections.fieldDraft.headings_links_images_and_all'),
    'richtext>longtext': t('collections.fieldDraft.headings_links_images_and_all_2'),
    'longtext>text': t('collections.fieldDraft.line_breaks_become_spaces'),
    'datetime>date': t('collections.fieldDraft.the_time_of_the_day'),
    'gallery>image': t('collections.fieldDraft.only_the_first_image_stays'),
    'multiref>ref': t('collections.fieldDraft.only_the_first_item_stays'),
    'text>number': t('collections.fieldDraft.texts_that_are_not_a'),
    'text>date': t('collections.fieldDraft.texts_that_are_not_a_2'),
    'text>datetime': t('collections.fieldDraft.texts_that_are_not_a_2'),
    'text>select': t('collections.fieldDraft.texts_that_are_not_one'),
    'text>url': t('collections.fieldDraft.texts_that_are_not_an'),
    'text>email': t('collections.fieldDraft.texts_that_are_not_an_2'),
    'text>color': t('collections.fieldDraft.texts_that_are_not_a_3'),
  };
  return notes[pair] ?? t('collections.fieldDraft.the_values_stay');
}
