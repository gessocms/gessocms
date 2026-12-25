import { useEffect, useState } from 'preact/hooks';
import { stateAt, type At, type State } from '../panels/design/breakpoints';
import { control, MOMENTS, takenAt, type Surface } from '../panels/design/controls';
import { ColorField, LengthField, SelectField } from '../panels/design/fields';
import { loadMore } from '../panels/design/loadMore';
import type { Unit } from '../panels/design/style';
import type { StateName, StyleName } from '../state';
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
/** The moments of text and buttons. A block style is worn by every kind of block. */
const PRESSED = MOMENTS.filter(([id]) => !['open', 'parent-hover'].includes(id));

type More = typeof import('../panels/design/More').More;

/** What one style of the site can say, with the names of the site first. */
export function StyleEditor({ family, look, names, dark, change }: {
  family: Family;
  look: LookStyle;
  names: Record<Group, Named[]>;
  /** The site has a dark mode. */
  dark: boolean;
  change: (style: Record<string, string>) => void;
}) {
  const [at, setAt] = useState<At>('');
  const [moment, setMoment] = useState<'' | StateName>('');
  const [night, setNight] = useState(false);
  const [open, setOpen] = useState(family === 'classes');
  const [All, setAll] = useState<More | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (open) loadMore().then((m) => setAll(() => m.More), () => setFailed(true));
  }, [open]);
  const state = `${night && dark ? 'dark:' : ''}${moment && `${moment}:`}` as State;
  const own = (prop: string) => look.style[at + state + prop] ?? '';
  const usual = { ...stateAt(look.style, at, '') };
  const wider = at === 'mobile:' ? 'tablet:' : '';
  // Where nothing is set, what holds is that of a wider screen, or of the state it is normally in.
  const from: Record<string, string> = state ? { ...usual, ...stateAt(look.style, wider, state) } : at ? stateAt(look.style, wider, '') : {};
  const write = (writes: Partial<Record<string, string>>) => {
    const next = { ...look.style };
    for (const [key, value] of Object.entries(writes)) {
      if (value?.trim()) next[key] = value.trim();
      else delete next[key];
    }
    change(next);
  };
  const put = (writes: Partial<Record<StyleName, string>>) => write(Object.fromEntries(Object.entries(writes).map(([prop, value]) => [at + state + prop, value])));
  const set = (prop: StyleName) => (value: string) => put({ [prop]: value });
  const surface: Surface = {
    value: own,
    from: (prop) => from[prop] ?? '',
    set: put,
    takes: takenAt(state),
    sides: (_, box) => (
      <Sides key={box + at} label={box === 'padding' ? [t('look.StyleEditor.space_above_and_below'), t('look.StyleEditor.space_on_the_sides')] : [t('look.StyleEditor.margin_above_and_below'), t('look.StyleEditor.margin_on_the_sides')]}
        names={names.space} value={own(box)} from={from[box]} change={set(box)} />
    ),
    names,
  };
  const color = (label: string, prop: StyleName) => <ColorField label={label} names={names.colors} from={from[prop]} value={own(prop)} onChange={set(prop)} />;
  const length = (label: string, prop: StyleName, group?: Group, units?: readonly Unit[]) => (
    <LengthField label={label} names={group && names[group]} from={from[prop]} value={own(prop)} units={units} fallback={units && ''} onChange={set(prop)} />
  );
  const select = (label: string, prop: StyleName, options: typeof LINES) => (
    <SelectField label={label} options={options} empty={from[prop] ? `— (${options.find((one) => one.value === from[prop])?.label ?? from[prop]})` : undefined} value={own(prop)} onChange={set(prop)} />
  );
  const button = family === 'buttons';
  const blocks = family === 'classes';
  const moments = blocks ? MOMENTS : PRESSED;
  return (
    <div class="look-style d">
      <div class="look-when">
        <div class="d-states" role="group" aria-label={t('look.StyleEditor.when_these_values_show')}>
          {[['', t('look.StyleEditor.normal')] as const, ...moments.slice(0, 2)].map(([value, label]) => <button type="button" key={value} aria-pressed={moment === value} onClick={() => setMoment(value)}>{label}</button>)}
          <select aria-label={t('panels.design.DesignPanel.other_moments')} value={moments.slice(2).some(([id]) => id === moment) ? moment : ''} onChange={(e) => setMoment(e.currentTarget.value as StateName)}>
            <option value="">{t('panels.design.DesignPanel.other')}</option>
            {moments.slice(2).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
        </div>
        <SelectField label={t('look.StyleEditor.on')} empty={WIDTHS[0]![1]} options={WIDTHS.slice(1).map(([value, label]) => ({ value, label }))} value={at} onChange={(value) => setAt(value as At)} />
        {dark && (
          <div class="d-states" role="group" aria-label={t('panels.design.DesignPanel.light_or_dark')}>
            {[false, true].map((value) => <button type="button" key={String(value)} aria-pressed={night === value} onClick={() => setNight(value)}>{value ? t('panels.design.DesignPanel.dark_mode') : t('panels.design.DesignPanel.light_mode')}</button>)}
          </div>
        )}
      </div>
      {moment && <p class="look-hint">{moment === 'hover' ? t('look.StyleEditor.what_changes_while_a_visitor') : moment === 'focus' ? t('look.StyleEditor.what_changes_when_a_visitor') : t('panels.design.DesignPanel.what_changes_only_then_the')}{family === 'text' && t('look.StyleEditor.only_links_and_buttons_change')}</p>}
      {!blocks && (
        <div class="look-fields">
          {color(t('look.StyleEditor.text'), 'color')}
          {(button || state) && color(t('look.StyleEditor.background'), 'background-color')}
          {(button || state) && color(t('look.StyleEditor.border'), 'border-color')}
          {!state && button && <>
            {select(t('look.StyleEditor.border_style'), 'border-style', BORDERS)}
            {length(t('look.StyleEditor.border_width'), 'border-width')}
            {length(t('look.StyleEditor.corners'), 'border-radius', 'radius')}
            {surface.sides('', 'padding')}
          </>}
          {!state && <>
            {length(t('look.StyleEditor.size'), 'font-size', 'type')}
            {select(t('look.StyleEditor.weight'), 'font-weight', WEIGHTS)}
            {length(t('look.StyleEditor.line_height'), 'line-height', 'line', ['', 'px', '%', 'rem', 'em'])}
            {length(t('look.StyleEditor.letter_spacing'), 'letter-spacing')}
          </>}
          {surface.takes('text-decoration') && select(t('look.StyleEditor.line'), 'text-decoration', LINES)}
          {state && control(surface, 'opacity', t('panels.design.DesignPanel.opacity'))}
        </div>
      )}
      {!blocks && <button type="button" class="d-all" aria-expanded={open} onClick={() => setOpen(!open)}>{t('panels.design.DesignPanel.all_settings')}</button>}
      {open && (All ? <All key={at + state} surface={surface} usual={!state && !at} styles={look.style} write={write} shown={blocks ? [] : state ? CHANGING : button ? [...TEXT, ...BUTTON] : TEXT} />
        : failed ? <p class="d-hint" role="alert">{t('panels.design.DesignPanel.could_not_load_them_reload')}</p> : <p class="d-note" role="status">{t('panels.design.DesignPanel.loading')}</p>)}
    </div>
  );
}

/** What has a field above. */
const TEXT: StyleName[] = ['color', 'font-size', 'font-weight', 'line-height', 'letter-spacing', 'text-decoration'];
const BUTTON: StyleName[] = ['background-color', 'border-color', 'border-style', 'border-width', 'border-radius', 'padding'];
const CHANGING: StyleName[] = ['color', 'background-color', 'border-color', 'text-decoration', 'opacity'];

/** The space inside or outside: above and below, and on both sides. */
function Sides({ label, names, value, from = '', change }: { label: [string, string]; names: Named[]; value: string; from?: string; change: (value: string) => void }) {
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
      <LengthField label={label[0]} names={names} from={usual.y} value={now.y} onChange={(y) => set({ y })} />
      <LengthField label={label[1]} names={names} from={usual.x} value={now.x} onChange={(x) => set({ x })} />
    </>
  );
}
