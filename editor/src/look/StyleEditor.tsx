import { useState } from 'preact/hooks';
import { stateAt, type At, type State } from '../panels/design/breakpoints';
import { ColorField, LengthField, OpacityField, SelectField } from '../panels/design/fields';
import type { Unit } from '../panels/design/style';
import type { Family, Group, LookStyle, Named } from './names';
import { t } from '../words';

const WEIGHTS = ['400', '500', '600', '700', '800'].map((value) => ({ value, label: value }));
const LINES = [
  { value: 'none', label: t('look.StyleEditor.is_none') },
  { value: 'underline', label: t('look.StyleEditor.is_underline') },
  { value: 'line-through', label: t('look.StyleEditor.line_through') },
];
const BORDERS = [
  { value: 'none', label: t('panels.design.DesignPanel.is_none') },
  { value: 'solid', label: t('panels.design.DesignPanel.is_solid') },
  { value: 'dashed', label: t('panels.design.DesignPanel.is_dashed') },
  { value: 'dotted', label: t('panels.design.DesignPanel.is_dotted') },
];
const WIDTHS: [At, string][] = [['', t('look.StyleEditor.every_screen')], ['tablet:', t('look.StyleEditor.tablets_and_phones')], ['mobile:', t('look.StyleEditor.phones')]];
const STATES: [State, string][] = [['', t('look.StyleEditor.normal')], ['hover:', t('look.StyleEditor.pointed_at')], ['focus:', t('look.StyleEditor.keyboard_focus')]];

/** Everything one text or button style can say, with the names of the site first. */
export function StyleEditor({ family, look, names, change }: {
  family: Family;
  look: LookStyle;
  names: Record<Group, Named[]>;
  change: (style: Record<string, string>) => void;
}) {
  const [at, setAt] = useState<At>('');
  const [state, setState] = useState<State>('');
  const own = (prop: string) => look.style[at + state + prop] ?? '';
  const usual = { ...stateAt(look.style, at, '') };
  const wider = at === 'mobile:' ? 'tablet:' : '';
  // Where nothing is set, what holds is that of a wider screen, or of the state it is normally in.
  const from = state ? { ...usual, ...stateAt(look.style, wider, state) } : at ? stateAt(look.style, wider, '') : {};
  const set = (prop: string) => (value: string) => {
    const { [at + state + prop]: _, ...rest } = look.style;
    change(value.trim() ? { ...rest, [at + state + prop]: value.trim() } : rest);
  };
  const color = (label: string, prop: string) => <ColorField label={label} names={names.colors} from={from[prop]} value={own(prop)} onChange={set(prop)} />;
  const length = (label: string, prop: string, group?: Group, units?: readonly Unit[]) => (
    <LengthField label={label} names={group && names[group]} from={from[prop]} value={own(prop)} units={units} fallback={units && ''} onChange={set(prop)} />
  );
  const select = (label: string, prop: string, options: typeof LINES) => (
    <SelectField label={label} options={options} empty={from[prop] ? `— (${options.find((one) => one.value === from[prop])?.label ?? from[prop]})` : undefined} value={own(prop)} onChange={set(prop)} />
  );
  const button = family === 'buttons';
  return (
    <div class="look-style d">
      <div class="look-when">
        <div class="d-states" role="group" aria-label={t('look.StyleEditor.when_these_values_show')}>
          {STATES.map(([value, label]) => <button type="button" key={value} aria-pressed={state === value} onClick={() => setState(value)}>{label}</button>)}
        </div>
        <SelectField label={t('look.StyleEditor.on')} empty={WIDTHS[0][1]} options={WIDTHS.slice(1).map(([value, label]) => ({ value, label }))} value={at} onChange={(value) => setAt(value as At)} />
      </div>
      {state && <p class="look-hint">{state === 'hover:' ? t('look.StyleEditor.what_changes_while_a_visitor') : t('look.StyleEditor.what_changes_when_a_visitor')}{!button && t('look.StyleEditor.only_links_and_buttons_change')}</p>}
      <div class="look-fields">
        {color(t('look.StyleEditor.text'), 'color')}
        {(button || state) && color(t('look.StyleEditor.background'), 'background-color')}
        {(button || state) && color(t('look.StyleEditor.border'), 'border-color')}
        {!state && button && <>
          {select(t('look.StyleEditor.border_style'), 'border-style', BORDERS)}
          {length(t('look.StyleEditor.border_width'), 'border-width')}
          {length(t('look.StyleEditor.corners'), 'border-radius', 'radius')}
          <Padding value={own('padding')} from={from.padding} change={set('padding')} />
        </>}
        {!state && <>
          {length(t('look.StyleEditor.size'), 'font-size', 'type')}
          {select(t('look.StyleEditor.weight'), 'font-weight', WEIGHTS)}
          {length(t('look.StyleEditor.line_height'), 'line-height', undefined, ['', 'px', '%', 'rem', 'em'])}
          {length(t('look.StyleEditor.letter_spacing'), 'letter-spacing')}
        </>}
        {select(t('look.StyleEditor.line'), 'text-decoration', LINES)}
        {state && <OpacityField value={own('opacity')} from={from.opacity} onChange={set('opacity')} />}
      </div>
    </div>
  );
}

/** The space inside a button: above and below, and on both sides. */
function Padding({ value, from = '', change }: { value: string; from?: string; change: (value: string) => void }) {
  const split = (padding: string) => {
    const [y = '', x = y] = padding.split(/\s+/);
    return { y, x };
  };
  const now = split(value);
  const usual = split(from);
  const set = (next: Partial<typeof now>) => {
    const { y, x } = { ...now, ...next };
    change(y || x ? `${y || usual.y || '0px'} ${x || usual.x || '0px'}` : '');
  };
  return (
    <>
      <LengthField label={t('look.StyleEditor.space_above_and_below')} from={usual.y} value={now.y} onChange={(y) => set({ y })} />
      <LengthField label={t('look.StyleEditor.space_on_the_sides')} from={usual.x} value={now.x} onChange={(x) => set({ x })} />
    </>
  );
}
