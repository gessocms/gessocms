/** Fields for values made of several parts: shadows, gradients, filters, movement and lines. */
import { SelectField, ColorField, LengthField } from './fields';
import { parseShadow, serializeShadow, type Choice, type Shadow } from './style';
import { t } from '../../words';

/** Parts between commas or spaces, leaving what is in brackets whole. */
export function split(value: string, by: ',' | ' '): string[] {
  const parts = value.match(by === ',' ? /(?:[^,()]|\((?:[^()]|\([^()]*\))*\))+/g : /(?:[^\s()]|\((?:[^()]|\([^()]*\))*\))+/g) ?? [];
  return parts.map((part) => part.trim()).filter(Boolean);
}

type Field = { label: string; value: string; from?: string; onChange: (value: string) => void };

/** One number with its unit written beside it. */
export function NumberField({ label, unit = '', value, from, onChange, step = 1 }: Field & { unit?: string; step?: number }) {
  return (
    <label class="d-row">
      <span>{label}</span>
      <span class="d-number">
        <input type="number" data-doc-input aria-label={label} step={step} value={value} placeholder={from} onInput={(e) => onChange(e.currentTarget.value)} />
        {unit && <i>{unit}</i>}
      </span>
    </label>
  );
}

const OWN = 'own';
/** The names that fit first, then a value made here. */
function named({ label, value, from, onChange }: Field, names: readonly Choice[], start: string) {
  const known = names.find((one) => one.css === value);
  const inherited = names.find((one) => one.css === from)?.name ?? from;
  return {
    own: !!value && value !== 'none' && !known,
    field: (
      <SelectField label={label} empty={inherited ? `— (${inherited})` : undefined} value={!value || value === 'none' || known ? value : OWN}
        options={[{ value: 'none', label: t('panels.design.effects.none') }, ...names.map(({ css, name }) => ({ value: css, label: name })), { value: OWN, label: t('panels.design.effects.make_one') }]}
        onChange={(next) => onChange(next === OWN ? (known?.value || start) : next)} />
    ),
  };
}

/** One shadow or several over each other. */
export function ShadowField({ colors = [], names = [], text, ...field }: Field & { names?: readonly Choice[]; colors?: readonly Choice[]; /** Shadows of letters have no spread. */ text?: boolean }) {
  const { label, value, onChange } = field;
  const { own, field: choice } = named(field, names, text ? '0 1px 2px rgb(0 0 0 / 40%)' : '0 4px 12px rgb(0 0 0 / 15%)');
  const all = own ? split(value, ',').flatMap((one) => parseShadow(one) ?? []) : [];
  const write = (next: Shadow[]) => onChange(next.map((one) => (text ? [one.x, one.y, one.blur, one.color].filter(Boolean).join(' ') : serializeShadow(one))).join(', ') || 'none');
  const put = (at: number, part: Partial<Shadow>) => write(all.map((one, i) => (i === at ? { ...one, ...part } : one)));
  return <div>
    {choice}
    {own && all.map((one, i) => {
      const nr = all.length > 1 ? ` ${i + 1}` : '';
      const line = (name: string, part: 'x' | 'y' | 'blur' | 'spread') => <LengthField label={name + nr} units={['px', 'rem', 'em']} value={one[part]} onChange={(v) => put(i, { [part]: v || '0' })} />;
      return (
        <div class="d-part" role="group" aria-label={label + nr} key={i}>
          {line(t('panels.design.DesignPanel.shadow_x'), 'x')}
          {line(t('panels.design.DesignPanel.shadow_y'), 'y')}
          {line(t('panels.design.DesignPanel.blur'), 'blur')}
          {!text && line(t('panels.design.DesignPanel.spread'), 'spread')}
          <ColorField label={t('panels.design.effects.shadow_color') + nr} names={colors} value={one.color} onChange={(color) => put(i, { color })} />
          {!text && <label class="d-row"><span>{t('panels.design.DesignPanel.inset')}</span><input type="checkbox" aria-label={t('panels.design.DesignPanel.inset_shadow') + nr} checked={one.inset} onChange={(e) => put(i, { inset: e.currentTarget.checked })} /></label>}
          {all.length > 1 && <button type="button" class="d-link" onClick={() => write(all.filter((_, at) => at !== i))}>{t('panels.design.effects.remove_shadow', { nr: i + 1 })}</button>}
        </div>
      );
    })}
    {own && all.length > 0 && all.length < 4 && <button type="button" class="d-link" onClick={() => write([...all, { ...all[all.length - 1]! }])}>{t('panels.design.effects.add_another_shadow')}</button>}
  </div>;
}

const WAYS = [
  { value: '180deg', label: t('panels.design.effects.downwards') },
  { value: '90deg', label: t('panels.design.effects.to_the_right') },
  { value: '135deg', label: t('panels.design.effects.across') },
  { value: 'circle', label: t('panels.design.effects.from_the_middle') },
];

/** From one colour to another. */
export function GradientField({ colors = [], names = [], ...field }: Field & { names?: readonly Choice[]; colors?: readonly Choice[] }) {
  const { own, field: choice } = named(field, names, t('panels.design.effects.linear_gradient135deg_var_site_accent'));
  const [, kind, inside = ''] = /^(linear|radial)-gradient\((.*)\)$/.exec(field.value) ?? [];
  const [way = '', first = '', ...rest] = split(inside, ',');
  const last = rest.at(-1) ?? '';
  const write = (part: { way?: string; first?: string; last?: string }) => {
    const next = { way, first, last, ...part };
    // A colour may have its place behind it: only the colour is another one.
    field.onChange(`${next.way === 'circle' ? 'radial' : 'linear'}-gradient(${[next.way, next.first, ...rest.slice(0, -1), next.last].join(', ')})`);
  };
  return <div>
    {choice}
    {own && kind && /deg$|^circle$/.test(way) && last && <div class="d-part" role="group" aria-label={field.label}>
      <SelectField label={t('panels.design.effects.runs')} options={WAYS} empty={way} value={way} onChange={(v) => v && write({ way: v })} />
      <ColorField label={t('panels.design.effects.first_color')} names={colors} value={first} onChange={(v) => v && write({ first: v })} />
      <ColorField label={t('panels.design.effects.last_color')} names={colors} value={last} onChange={(v) => v && write({ last: v })} />
    </div>}
  </div>;
}

/** What a function is called, in which unit it is written and the number at which it changes nothing. */
type Part = [fn: string, label: string, unit: string, none: number];
export const FILTERS: Part[] = [
  ['blur', t('panels.design.DesignPanel.blur'), 'px', 0],
  ['brightness', t('panels.design.effects.brightness'), '%', 100],
  ['contrast', t('panels.design.effects.contrast'), '%', 100],
  ['saturate', t('panels.design.effects.colourfulness'), '%', 100],
  ['grayscale', t('panels.design.effects.black_and_white'), '%', 0],
];
export const BEHIND: Part[] = [['blur', t('panels.design.effects.blur_what_is_behind'), 'px', 0]];
export const MOVES: Part[] = [
  ['translatex', t('panels.design.effects.move_sideways'), 'px', 0],
  ['translatey', t('panels.design.effects.move_down'), 'px', 0],
  ['rotate', t('panels.design.effects.turn'), 'deg', 0],
  ['scale', t('panels.design.effects.size'), '%', 100],
];
const WRITTEN: Record<string, string> = { translatex: 'translateX', translatey: 'translateY' };

/** The numbers of `blur(4px) brightness(80%)` by function, or null when it says more than the fields can. */
export function readParts(value: string, parts: readonly Part[]): Record<string, string> | null {
  if (!value || value === 'none') return {};
  const out: Record<string, string> = {};
  for (const one of split(value, ' ')) {
    const [, fn = '', number = '', unit = ''] = /^([a-z]+)\((-?[\d.]+)([a-z%]*)\)$/i.exec(one) ?? [];
    const part = parts.find(([name]) => name === fn.toLowerCase());
    if (!part || (unit && unit !== part[2])) return null;
    out[part[0]] = !unit && part[2] === '%' ? String(Math.round(Number(number) * 1000) / 10) : number;
  }
  return out;
}
export const writeParts = (numbers: Record<string, string>, parts: readonly Part[]): string =>
  parts.flatMap(([fn, , unit, none]) => {
    const number = numbers[fn];
    return !number || !Number.isFinite(Number(number)) || Number(number) === none ? [] : [`${WRITTEN[fn] ?? fn}(${Number(number)}${unit})`];
  }).join(' ');

/** One number for each function. Null when the value says more than that. */
export function PartsField({ parts, value, from, onChange }: Omit<Field, 'label'> & { parts: readonly Part[] }) {
  const numbers = readParts(value, parts);
  const usual = readParts(from ?? '', parts) ?? {};
  if (!numbers) return null;
  return <div>{parts.map(([fn, label, unit, none]) => (
    <NumberField key={fn} label={label} unit={unit === 'deg' ? '°' : unit} value={numbers[fn] ?? ''} from={usual[fn] ?? String(none)}
      onChange={(v) => onChange(writeParts({ ...usual, ...numbers, [fn]: v }, parts))} />
  ))}</div>;
}

const LINES = ['solid', 'dashed', 'dotted', 'double'].map((value) => ({ value, label: value }));

/** A line at one side: how wide it is, how it is drawn and its colour. */
export function LineField({ value, onChange, colors }: Omit<Field, 'label'> & { colors?: readonly Choice[] }) {
  const parts = split(value, ' ');
  const width = parts.find((part) => /^[\d.]/.test(part)) ?? '';
  const drawn = parts.find((part) => LINES.some((one) => one.value === part)) ?? '';
  const color = parts.find((part) => part !== width && part !== drawn) ?? '';
  const write = (part: { width?: string; drawn?: string; color?: string }) => {
    const next = { width, drawn, color, ...part };
    onChange(next.width || next.drawn || next.color ? [next.width || '1px', next.drawn || 'solid', next.color || 'currentcolor'].join(' ') : '');
  };
  const none = (next: string) => (next ? undefined : { width: '', drawn: '', color: '' });
  return <>
    <LengthField label={t('panels.design.effects.line_width')} units={['px', 'rem', 'em']} value={width} onChange={(v) => write(none(v) ?? { width: v })} />
    <SelectField label={t('panels.design.effects.line_style')} options={LINES} value={drawn} onChange={(v) => write(none(v) ?? { drawn: v })} />
    <ColorField label={t('panels.design.effects.line_color')} names={colors} value={color} onChange={(v) => write({ color: v })} />
  </>;
}
