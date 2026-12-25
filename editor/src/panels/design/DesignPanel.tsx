import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { kindLabel } from '../../canvas/kinds';
import type { Named } from '../../look/names';
import type { Node, StyleKey, StyleName } from '../../state';
import { shownNode, shownRoot } from '../../state/store';
import { DEVICES } from '../../state/device';
import { can } from '../../state/role';
import { useNames } from '../../look/site';
import { useHard } from './hard';
import { applyStyles, wearOps } from './apply';
import { allSides, atDevice, isLinked, narrower, oneSide, overrides, sideNames, stateAt, styleAt, type State } from './breakpoints';
import { host } from './host';
import { ColorField, LengthField, OpacityField, SelectField, SpacingField } from './fields';
import { parseColor, parseShadow, readProp, readSides, serializeShadow, type Unit } from './style';
import { t } from '../../words';

const DISPLAY = [
  { value: 'block', label: 'block' },
  { value: 'flex', label: 'flex' },
  { value: 'grid', label: 'grid' },
  { value: 'inline', label: 'inline' },
  { value: 'inline-block', label: 'inline-block' },
  { value: 'inline-flex', label: 'inline-flex' },
  { value: 'none', label: 'none' },
];
const FLEX_DIR = [
  { value: 'row', label: 'row' },
  { value: 'column', label: 'column' },
  { value: 'row-reverse', label: 'row-reverse' },
  { value: 'column-reverse', label: 'column-reverse' },
];
const WRAP = [
  { value: 'wrap', label: 'wrap' },
  { value: 'nowrap', label: t('panels.design.DesignPanel.one_line') },
];
const ALIGN = [
  { value: 'flex-start', label: 'start' },
  { value: 'center', label: 'center' },
  { value: 'flex-end', label: 'end' },
  { value: 'stretch', label: 'stretch' },
  { value: 'baseline', label: 'baseline' },
];
const JUSTIFY = [
  { value: 'flex-start', label: 'start' },
  { value: 'center', label: 'center' },
  { value: 'flex-end', label: 'end' },
  { value: 'space-between', label: 'between' },
  { value: 'space-around', label: 'around' },
];
const FONTS = [
  { value: 'inherit', label: t('panels.design.DesignPanel.inherit') },
  { value: 'system-ui, sans-serif', label: t('panels.design.DesignPanel.system') },
  { value: 'Georgia, serif', label: t('panels.design.DesignPanel.serif') },
  { value: 'ui-monospace, Menlo, Consolas, monospace', label: t('panels.design.DesignPanel.mono') },
];
const WEIGHTS = [
  { value: '400', label: '400' },
  { value: '500', label: '500' },
  { value: '600', label: '600' },
  { value: '700', label: '700' },
];
const ALIGNS = [
  { value: 'left', label: 'left' },
  { value: 'center', label: 'center' },
  { value: 'right', label: 'right' },
  { value: 'justify', label: 'justify' },
];
const BORDERS = [
  { value: 'none', label: 'none' },
  { value: 'solid', label: 'solid' },
  { value: 'dashed', label: 'dashed' },
  { value: 'dotted', label: 'dotted' },
];

const LINES = [
  { value: 'none', label: 'none' },
  { value: 'underline', label: 'underline' },
  { value: 'line-through', label: t('panels.design.DesignPanel.line_through') },
];
const STATES: [State, string][] = [['', t('panels.design.DesignPanel.normal')], ['hover:', t('panels.design.DesignPanel.pointed_at')], ['focus:', t('panels.design.DesignPanel.keyboard_focus')]];

type Fields = typeof import('./ContentFields').ContentFields;

function loadFields(): Promise<{ ContentFields: Fields }> {
  const url = './contentFields.js';
  return import.meta.env.DEV ? import('./ContentFields') : import(/* @vite-ignore */ url);
}

function loadMaking(): Promise<typeof import('../../parts/Making')> {
  const url = './partLooks.js';
  return import.meta.env.DEV ? import('../../parts/Making') : import(/* @vite-ignore */ url);
}
function Leaves(props: { node: Node; canEdit: boolean }) {
  const [part, set] = useState<Awaited<ReturnType<typeof loadMaking>>>();
  useEffect(() => void loadMaking().then(set, () => {}), []);
  return part ? <part.Leaves {...props} /> : null;
}

const WHERE = {
  '': t('panels.design.DesignPanel.changes_apply_to_every_screen'),
  'tablet:': t('panels.design.DesignPanel.changes_apply_to_tablets_and'),
  'mobile:': t('panels.design.DesignPanel.changes_apply_to_phones_480'),
};
type Options = readonly { value: string; label: string }[];

export function DesignPanel() {
  const { useDoc, store } = host();
  const root = useDoc(shownRoot);
  const inPart = useDoc((s) => s.page?.kind === 'part');
  const names = useNames(useDoc((s) => s.page?.siteId));
  const at = atDevice(useDoc((s) => s.device));
  const node = useDoc(shownNode);
  const also = useDoc((s) => s.also);
  const canEdit = can('edit');
  const [state, setState] = useState<State>('');
  const [linked, setLinked] = useState({ padding: true, margin: true });
  const [Fields, setFields] = useState<Fields | null>(null);

  useEffect(() => {
    void loadFields().then((m) => setFields(() => m.ContentFields));
  }, []);

  useEffect(() => {
    setLinked({ padding: true, margin: true });
  }, [node?.id, at]);
  useEffect(() => setState(''), [node?.id]);
  const hard = useHard(root, node?.id, names);

  if (!node) return <div class="d-empty">
    <strong>{t('panels.design.DesignPanel.select_a_layer')}</strong>
    <p>{t('panels.design.DesignPanel.choose_an_element_on_the')}</p>
    <p>{t('panels.design.DesignPanel.double_click_text_on_the')}</p>
  </div>;

  const id = node.id;
  const p = styleAt(node, at);
  const styles = names && (node.kind === 'button' ? names.buttons : ['text', 'heading', 'link'].includes(node.kind) ? names.text : undefined);
  const worn = 'look' in node.props ? node.props.look : undefined;
  const look = styles?.find((one) => one.id === worn);
  /** What the chosen style sets, where the block says nothing itself. */
  const from = look ? styleAt({ style: look.style, props: {} } as typeof node, at) : {};
  const own = overrides(node, at);
  const shadow = parseShadow(readProp(p, 'box-shadow')) ?? { inset: false, x: '', y: '', blur: '', spread: '', color: '' };

  const set = (prop: StyleName, value: string) => applyStyles(id, [{ prop: `${at}${prop}`, value }]);
  const setShadow = (next: typeof shadow) => {
    const has = next.x || next.y || next.blur || next.spread || next.color;
    set('box-shadow', has ? serializeShadow(next) : '');
  };

  /** A control, whether this device sets it itself, and where else it is set. */
  const cell = (label: string, names: StyleName[], field: ComponentChildren) => {
    const mine = names.filter((n) => own.includes(`${at}${n}`));
    const also = narrower(node, at, names);
    return (
      <div class={mine.length ? 'd-cell is-own' : 'd-cell'}>
        {field}
        {mine.length > 0 && (
          <button
            type="button"
            class="d-link"
            aria-label={t('panels.design.DesignPanel.reset') + label}
            title={t('panels.design.DesignPanel.use_the_value_from_wider')}
            onClick={() => applyStyles(id, mine.map((n) => ({ prop: `${at}${n}`, value: '' })))}
          >
            {t('panels.design.DesignPanel.reset_2')}
          </button>
        )}
        {also.length > 0 && <small>{t('panels.design.DesignPanel.set_separately_for', { also: also.map((id) => DEVICES.find((d) => d.id === id)!.label.toLowerCase()).join(' and ') })}</small>}
      </div>
    );
  };
  const { space, radius, type, colors } = names ?? {};
  const sizes: { [P in StyleName]?: Named[] } = { 'font-size': type, gap: space, 'border-radius': radius };
  const length = (label: string, prop: StyleName, units?: readonly Unit[]) =>
    cell(label, [prop], <LengthField label={label} units={units} fallback={units && ''} names={sizes[prop]} from={from[prop]} value={readProp(p, prop)} onChange={(v) => set(prop, v)} />);
  const select = (label: string, prop: StyleName, options: Options) =>
    cell(label, [prop], <SelectField label={label} options={options} empty={from[prop] ? `— (${from[prop]})` : undefined} value={readProp(p, prop)} onChange={(v) => set(prop, v)} />);
  const color = (label: string, prop: StyleName) =>
    cell(label, [prop], <ColorField label={label} names={colors} from={from[prop]} value={readProp(p, prop)} onChange={(v) => {
      if (!v.trim() || parseColor(v)) set(prop, v);
    }} />);
  const spacing = (label: string, box: 'padding' | 'margin') => {
    const sides = readSides(p, box);
    return cell(label, [box, ...sideNames(box)], (
      <SpacingField
        label={label}
        sides={sides}
        names={space}
        from={readSides(from, box)}
        linked={linked[box] && isLinked(node, at, box)}
        onLinked={(link) => {
          setLinked({ ...linked, [box]: link });
          if (link && !isLinked(node, at, box)) applyStyles(id, allSides(at, box, sides.top || '0px'));
        }}
        onAll={(v) => applyStyles(id, allSides(at, box, v))}
        onSide={(side, v) => applyStyles(id, oneSide(node, at, box, side, v))}
      />
    ));
  };

  const stateful = node.kind === 'link' || node.kind === 'button';
  const textLayer = ['text', 'heading', 'link', 'button'].includes(node.kind);
  const typography = (
    <details class="d-sec" open={textLayer}>
      <summary>{t('panels.design.DesignPanel.typography')}</summary>
      {select(t('panels.design.DesignPanel.font'), 'font-family', FONTS)}
      {length(t('panels.design.DesignPanel.font_size'), 'font-size')}
      {select(t('panels.design.DesignPanel.weight'), 'font-weight', WEIGHTS)}
      {length(t('panels.design.DesignPanel.line_height'), 'line-height', ['', 'px', '%', 'rem', 'em'])}
      {length(t('panels.design.DesignPanel.tracking'), 'letter-spacing')}
      {select(t('panels.design.DesignPanel.alignment'), 'text-align', ALIGNS)}
      {color(t('panels.design.DesignPanel.text_color'), 'color')}
      {stateful && select(t('panels.design.DesignPanel.line'), 'text-decoration', LINES)}
    </details>
  );

  // Beside the values for a state are those the block has the rest of the time.
  const now = stateAt(node.style, at, state);
  const usual = { ...from, ...p, ...stateAt(look?.style, at, state) };
  const inState = (prop: StyleName, field: (value: string, change: (value: string) => void) => ComponentChildren) => {
    const key = `${at}${state}${prop}` as StyleKey;
    const mine = Object.hasOwn(node.style ?? {}, key);
    return (
      <div class={mine ? 'd-cell is-own' : 'd-cell'}>
        {field(now[prop] ?? '', (value) => applyStyles(id, [{ prop: key, value }]))}
        {mine && <button type="button" class="d-link" aria-label={t('panels.design.DesignPanel.reset_2')} onClick={() => applyStyles(id, [{ prop: key, value: '' }])}>{t('panels.design.DesignPanel.reset_2')}</button>}
      </div>
    );
  };
  const colorInState = (label: string, prop: StyleName) =>
    inState(prop, (value, change) => <ColorField label={label} names={colors} from={usual[prop]} value={value} onChange={change} />);

  return (
    <fieldset key={id} class="d" disabled={!canEdit}>
      <p class="d-kind">{kindLabel(node.kind)}</p>
      {Fields && <Fields node={node} canEdit={canEdit} />}
      {inPart && can('design') && <Leaves node={node} canEdit={canEdit} />}
      {/* The look of a shared part is that of its blocks. */}
      {node.kind !== 'part' && <>
      <div class="d-at">
        <p>{WHERE[at]}{!!also?.length && ' ' + t('panels.design.DesignPanel.to_all', { count: also.length + 1 })}</p>
        {own.length > 0 && (
          <button type="button" class="d-link" onClick={() => applyStyles(id, own.map((prop) => ({ prop, value: '' })))}>
            {t('panels.design.DesignPanel.reset_all', { count: own.length })}
          </button>
        )}
      </div>
      {hard && <p class="d-weak" role="status">{t('panels.design.DesignPanel.hard_to_read_contrast_or', { value: Math.floor(hard.ratio * 10) / 10, needed: hard.needed })}</p>}
      {styles && (
        <div class="d-look">
          <SelectField label={node.kind === 'button' ? t('panels.design.DesignPanel.button_style') : t('panels.design.DesignPanel.text_style')} empty={t('panels.design.DesignPanel.none')} value={worn ?? ''}
            options={styles.map((one) => ({ value: one.id, label: one.name }))}
            onChange={(v) => {
              const ops = wearOps(node, styles.find((one) => one.id === v));
              if (ops.length) store.apply(ops);
            }} />
          {look && <small>{can('manageAppearance') ? <a href={`?tab=Themes#${node.kind === 'button' ? 'buttons' : 'text'}`}>{t('panels.design.DesignPanel.change_everywhere', { name: look.name })}</a> : t('panels.design.DesignPanel.is_the_same_everywhere', { name: look.name })}</small>}
        </div>
      )}
      {stateful && (
        <div class="d-states" role="group" aria-label={t('panels.design.DesignPanel.when_these_values_show')}>
          {STATES.map(([value, label]) => <button type="button" key={value} aria-pressed={state === value} onClick={() => setState(value)}>{label}</button>)}
        </div>
      )}
      {state ? (
        <section class="d-sec">
          <p class="d-about">{state === 'hover:' ? t('panels.design.DesignPanel.what_changes_while_a_visitor') : t('panels.design.DesignPanel.what_changes_when_a_visitor')}</p>
          {colorInState(t('panels.design.DesignPanel.text_color'), 'color')}
          {colorInState(t('panels.design.DesignPanel.fill'), 'background-color')}
          {colorInState(t('panels.design.DesignPanel.border_color'), 'border-color')}
          {inState('text-decoration', (value, change) => <SelectField label={t('panels.design.DesignPanel.line')} options={LINES} empty={usual['text-decoration'] ? `— (${usual['text-decoration']})` : undefined} value={value} onChange={change} />)}
          {inState('opacity', (value, change) => <OpacityField value={value} from={usual.opacity} onChange={change} />)}
        </section>
      ) : <>
      {textLayer && typography}
      <details class="d-sec" open={!textLayer && node.kind !== 'image'}>
        <summary>{t('panels.design.DesignPanel.layout')}</summary>
        {select(t('panels.design.DesignPanel.display'), 'display', DISPLAY)}
        {select(t('panels.design.DesignPanel.direction'), 'flex-direction', FLEX_DIR)}
        {select(t('panels.design.DesignPanel.wrap'), 'flex-wrap', WRAP)}
        {length(t('panels.design.DesignPanel.gap'), 'gap')}
        {select(t('panels.design.DesignPanel.align'), 'align-items', ALIGN)}
        {select(t('panels.design.DesignPanel.justify'), 'justify-content', JUSTIFY)}
      </details>

      <details class="d-sec" open>
        <summary>{t('panels.design.DesignPanel.spacing')}</summary>
        {spacing(t('panels.design.DesignPanel.padding'), 'padding')}
        {spacing(t('panels.design.DesignPanel.margin'), 'margin')}
      </details>

      <details class="d-sec" open={node.kind === 'image'}>
        <summary>{t('panels.design.DesignPanel.size')}</summary>
        {length(t('panels.design.DesignPanel.width'), 'width')}
        {length(t('panels.design.DesignPanel.height'), 'height')}
        {length(t('panels.design.DesignPanel.min_w'), 'min-width')}
        {length(t('panels.design.DesignPanel.min_h'), 'min-height')}
        {length(t('panels.design.DesignPanel.max_w'), 'max-width')}
        {length(t('panels.design.DesignPanel.max_h'), 'max-height')}
      </details>

      {!textLayer && typography}

      <details class="d-sec">
        <summary>{t('panels.design.DesignPanel.background')}</summary>
        {color(t('panels.design.DesignPanel.fill'), 'background-color')}
      </details>

      <details class="d-sec">
        <summary>{t('panels.design.DesignPanel.border')}</summary>
        {length(t('panels.design.DesignPanel.border_width'), 'border-width')}
        {select(t('panels.design.DesignPanel.style'), 'border-style', BORDERS)}
        {color(t('panels.design.DesignPanel.border_color'), 'border-color')}
        {length(t('panels.design.DesignPanel.radius'), 'border-radius')}
      </details>

      <details class="d-sec">
        <summary>{t('panels.design.DesignPanel.effects')}</summary>
        {cell(t('panels.design.DesignPanel.shadow'), ['box-shadow'], (
          <div>
            <LengthField label={t('panels.design.DesignPanel.shadow_x')} value={shadow.x} onChange={(v) => setShadow({ ...shadow, x: v })} />
            <LengthField label={t('panels.design.DesignPanel.shadow_y')} value={shadow.y} onChange={(v) => setShadow({ ...shadow, y: v })} />
            <LengthField label={t('panels.design.DesignPanel.blur')} value={shadow.blur} onChange={(v) => setShadow({ ...shadow, blur: v })} />
            <LengthField label={t('panels.design.DesignPanel.spread')} value={shadow.spread} onChange={(v) => setShadow({ ...shadow, spread: v })} />
            <ColorField label={t('panels.design.DesignPanel.shadow')} names={colors} value={shadow.color} onChange={(v) => setShadow({ ...shadow, color: v })} />
            <label class="d-row">
              <span>{t('panels.design.DesignPanel.inset')}</span>
              <input
                type="checkbox"
                aria-label={t('panels.design.DesignPanel.inset_shadow')}
                checked={shadow.inset}
                onChange={(e) => setShadow({ ...shadow, inset: e.currentTarget.checked })}
              />
            </label>
          </div>
        ))}
        {cell(t('panels.design.DesignPanel.opacity'), ['opacity'], (
          <OpacityField value={readProp(p, 'opacity')} from={from.opacity} onChange={(v) => set('opacity', v)} />
        ))}
      </details>
      </>}
      </>}
    </fieldset>
  );
}
