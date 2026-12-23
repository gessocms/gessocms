/** What the form of a field asks for, by type. The rules live in gesso-core/src/content/field.rs. */
import type { FieldInput } from './api';
import { CONVERSIONS, fieldKey, type Field, type FieldOptions, type FieldType, type SubField } from './model';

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
    case 'number': return ['Lowest value', 'Highest value'];
    case 'text': case 'longtext': case 'richtext': return ['Shortest, in characters', 'Longest, in characters'];
    case 'select': return multiple ? ['Fewest choices', 'Most choices'] : null;
    case 'gallery': return ['Fewest images', 'Most images'];
    case 'repeater': return ['Fewest rows', 'Most rows'];
    default: return ['Fewest items', 'Most items'];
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
    'richtext>text': 'Headings, links, images and all formatting go. The words stay, on one line.',
    'richtext>longtext': 'Headings, links, images and all formatting go. The words stay.',
    'longtext>text': 'Line breaks become spaces.',
    'datetime>date': 'The time of the day goes.',
    'gallery>image': 'Only the first image stays.',
    'multiref>ref': 'Only the first item stays.',
    'text>number': 'Texts that are not a number go.',
    'text>date': 'Texts that are not a date go.',
    'text>datetime': 'Texts that are not a date go.',
    'text>select': 'Texts that are not one of the choices go.',
    'text>url': 'Texts that are not an address go.',
    'text>email': 'Texts that are not an email address go.',
    'text>color': 'Texts that are not a color go.',
  };
  return notes[pair] ?? 'The values stay.';
}
