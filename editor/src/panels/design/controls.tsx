import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { props as known } from 'virtual:styles/all';
import { cssOk } from '../../canvas/css';
import type { Group, Named } from '../../look/names';
import type { StateName, StyleName } from '../../state';
import { hasState } from './moments';
import { ColorField, LengthField, OpacityField, SelectField, SpacingField } from './fields';
import type { Side, Sides } from './style';
import { t } from '../../words';

/** Something with styles that the controls change: a block, or a style of the site. */
export interface Surface {
  /** What it says itself. */
  value: (prop: StyleName) => string;
  /** What holds while it says nothing. */
  from: (prop: StyleName) => string;
  /** As one step. An empty value takes a style away. */
  set: (writes: Partial<Record<StyleName, string>>) => void;
  /** Whether a style can be set at the moment being worked on. */
  takes: (prop: StyleName) => boolean;
  /** One value for all sides of a box, or one for each. */
  sides: (label: string, box: 'padding' | 'margin') => ComponentChildren;
  /** What stands around a control: how to reset it, and where else it is set. */
  cell?: (label: string, props: StyleName[], field: ComponentChildren) => ComponentChildren;
  names?: Partial<Record<Group, Named[]>>;
}

type Options = readonly { value: string; label: string }[];

const GROUP: Record<string, Group> = { color: 'colors' };
export const namesFor = ({ names }: Surface, prop: StyleName): Named[] => {
  const theme = known[prop]?.theme;
  return (theme && names?.[GROUP[theme] ?? (theme as Group)]) || [];
};

/** What the words of CSS are called here. The others are shown as they are. */
const WORDS: Record<string, string> = {
  'flex-start': t('panels.design.controls.start'), 'flex-end': t('panels.design.controls.end'), start: t('panels.design.controls.start'), end: t('panels.design.controls.end'), 'space-between': t('panels.design.controls.between'), 'space-around': t('panels.design.controls.around'), 'space-evenly': t('panels.design.controls.evenly'),
  nowrap: t('panels.design.controls.one_line'), wrap: t('panels.design.controls.several_lines'), 'line-through': t('panels.design.controls.line_through'),
  block: t('panels.design.controls.is_block'), flex: t('panels.design.controls.is_flex'), grid: t('panels.design.controls.is_grid'), inline: t('panels.design.controls.is_inline'),
  'inline-block': t('panels.design.controls.is_inline_block'), 'inline-flex': t('panels.design.controls.is_inline_flex'), none: t('panels.design.controls.is_none'), row: t('panels.design.controls.is_row'),
  column: t('panels.design.controls.is_column'), 'row-reverse': t('panels.design.controls.is_row_reverse'), 'column-reverse': t('panels.design.controls.is_column_reverse'), center: t('panels.design.controls.is_center'),
  stretch: t('panels.design.controls.is_stretch'), baseline: t('panels.design.controls.is_baseline'), left: t('panels.design.controls.is_left'), right: t('panels.design.controls.is_right'),
  justify: t('panels.design.controls.is_justify'), solid: t('panels.design.controls.is_solid'), dashed: t('panels.design.controls.is_dashed'), dotted: t('panels.design.controls.is_dotted'),
  underline: t('panels.design.controls.is_underline'), normal: t('panels.design.controls.is_normal'), italic: t('panels.design.controls.is_italic'), double: t('panels.design.controls.is_double'),
  visible: t('panels.design.controls.is_visible'), hidden: t('panels.design.controls.is_hidden'), uppercase: t('panels.design.controls.is_uppercase'), lowercase: t('panels.design.controls.is_lowercase'),
  capitalize: t('panels.design.controls.is_capitalize'), auto: t('panels.design.controls.is_auto'), cover: t('panels.design.controls.is_cover'), contain: t('panels.design.controls.is_contain'),
  fill: t('panels.design.controls.is_fill'), light: t('panels.design.controls.is_light'), dark: t('panels.design.controls.is_dark'),
};
const UNITLESS = ['', 'px', '%', 'rem', 'em'] as const;

const optionsOf = (values: readonly string[]): Options =>
  // `start` says the same as `flex-start` there.
  values.filter((value) => !values.includes('flex-' + value)).map((value) => ({ value, label: WORDS[value] ?? value }));

/** The words of the site for a style, and after them plain values. */
export function choices(surface: Surface, prop: StyleName, plain: Options): Options {
  return [...namesFor(surface, prop).map(({ css, name }) => ({ value: css, label: name })), ...plain];
}

const FONTS: Options = [
  { value: 'inherit', label: t('panels.design.controls.that_of_the_page') },
  { value: 'system-ui, sans-serif', label: t('panels.design.controls.system') },
  { value: 'Georgia, serif', label: t('panels.design.controls.serif') },
  { value: 'ui-monospace, Menlo, Consolas, monospace', label: t('panels.design.controls.mono') },
];

/** One line of the panel for a style, with the field that its values need. Nothing where it cannot be set. */
export function control(surface: Surface, prop: StyleName, label: string, given?: Options): ComponentChildren {
  if (!surface.takes(prop)) return null;
  if (prop === 'padding' || prop === 'margin') return surface.sides(label, prop);
  const value = surface.value(prop);
  const from = surface.from(prop);
  const change = (next: string) => surface.set({ [prop]: next });
  const takes = known[prop]?.value;
  const names = namesFor(surface, prop);
  const field = () => {
    const options = given ? choices(surface, prop, given) : Array.isArray(takes) ? optionsOf(takes)
      : prop === 'font-family' ? choices(surface, prop, FONTS)
      : takes === 'weight' ? choices(surface, prop, ['300', '400', '500', '600', '700', '800', '900'].map((value) => ({ value, label: value }))) : undefined;
    if (options) return <SelectField label={label} options={options} empty={from ? `— (${options.find((one) => one.value === from)?.label ?? from})` : undefined} value={value} onChange={change} />;
    if (takes === 'color') return <ColorField label={label} names={names} from={from} value={value} onChange={change} />;
    if (takes === 'opacity') return <OpacityField value={value} from={from} onChange={change} />;
    if (takes === 'line') return <LengthField label={label} units={UNITLESS} fallback="" names={names} from={from} value={value} onChange={change} />;
    if (['length', 'box', 'gap'].includes(String(takes)) && !/\s/.test(value)) return <LengthField label={label} names={names} from={from} value={value} onChange={change} />;
    return <TextField label={label} prop={prop} value={value} from={from} onChange={change} />;
  };
  return surface.cell ? surface.cell(label, [prop], field()) : field();
}

/** Whether a value is one that the property takes. The server says so again. */
export const fits = (prop: StyleName, value: string) =>
  cssOk(prop, value) && (known[prop]?.value !== 'integer' || /^-?\d{1,4}$|^auto$/.test(value.trim())) && (globalThis.CSS?.supports?.(prop, value) ?? true);

/** A value that is written out. It counts once it is one. */
export function TextField({ label, prop, value, from, onChange }: { label: string; prop: StyleName; value: string; from?: string; onChange: (value: string) => void }) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const wrong = !!draft.trim() && !fits(prop, draft);
  return (
    <label class="d-row">
      <span>{label}</span>
      <input data-doc-input aria-label={label} value={draft} placeholder={from} maxLength={256} spellcheck={false} aria-invalid={wrong || undefined}
        onInput={(e) => {
          const next = e.currentTarget.value;
          setDraft(next);
          if (!next.trim() || fits(prop, next)) onChange(next);
        }}
        onBlur={() => setDraft(value)} />
    </label>
  );
}

/** What a moment is called, in the order they are offered. */
export const MOMENTS: [StateName, string][] = [
  ['hover', t('panels.design.controls.pointed_at')],
  ['focus', t('panels.design.controls.keyboard_focus')],
  ['active', t('panels.design.controls.pressed')],
  ['visited', t('panels.design.controls.already_visited')],
  ['current', t('panels.design.controls.leads_to_this_page')],
  ['open', t('panels.design.controls.open')],
  ['parent-hover', t('panels.design.controls.its_box_is_pointed_at')],
];

/** The moments in which a block can look different. */
export function momentsOf(kind: string): typeof MOMENTS {
  return MOMENTS.filter(([id]) => hasState(kind, id));
}

/** Whether a style can be set under `when`, such as `dark:hover:`. In dark mode those are offered that change with the light. */
export const takenAt = (when: string) => (prop: StyleName) => cssOk(when + prop, '0') && (when !== 'dark:' || !!known[prop]?.states);

/** Padding or margin, all sides at once or one by one. */
export function Spacing(props: { label: string; sides: Sides; from: Sides; names?: Named[]; same: boolean; onAll: (value: string) => void; onSide: (side: Side, value: string) => void }) {
  const [linked, link] = useState(true);
  const { same, ...rest } = props;
  return <SpacingField {...rest} linked={linked && same} onLinked={(next) => {
    link(next);
    if (next && !same) props.onAll(props.sides.top || '0px');
  }} />;
}

