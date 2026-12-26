import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { blockLabel } from '../../canvas/kinds';
import type { Node, StateName, StyleKey, StyleName } from '../../state';
import { shownNode, shownRoot } from '../../state/store';
import { DEVICES } from '../../state/device';
import { can } from '../../state/role';
import { useNames } from '../../look/site';
import { useHard } from './hard';
import { blockOf } from '../../blocks/registry';
import { applyStyles, applyToAll, classesOf, takeOffOps, wearOps } from './apply';
import { colorAround, wornBy } from './around';
import { allSides, atDevice, isLinked, narrower, oneSide, overrides, sideNames, stateAt, styleAt, type State } from './breakpoints';
import { control, momentsOf, Spacing, takenAt, type Surface } from './controls';
import { host } from './host';
import { loadMore } from './loadMore';
import { SelectField } from './fields';
import { readProp, readSides } from './style';
import { t } from '../../words';

type Fields = typeof import('./ContentFields').ContentFields;
type More = typeof import('./More').More;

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

/** What a block is for each location, on a site that has them. */
function loadRules(): Promise<typeof import('../../locations/Rules')> {
  const url = './locationRules.js';
  return import.meta.env.DEV ? import('../../locations/Rules') : import(/* @vite-ignore */ url);
}
function OfLocations(props: { node: Node; canEdit: boolean }) {
  const [rules, set] = useState<Awaited<ReturnType<typeof loadRules>>>();
  useEffect(() => void loadRules().then(set, () => {}), []);
  return rules ? <rules.Rules {...props} /> : null;
}

const WHERE = {
  '': t('panels.design.DesignPanel.changes_apply_to_every_screen'),
  'tablet:': t('panels.design.DesignPanel.changes_apply_to_tablets_and'),
  'mobile:': t('panels.design.DesignPanel.changes_apply_to_phones_480'),
};

const LABELS = {
  'font-size': t('panels.design.DesignPanel.font_size'),
  'font-weight': t('panels.design.DesignPanel.weight'),
  'text-align': t('panels.design.DesignPanel.alignment'),
  color: t('panels.design.DesignPanel.text_color'),
  'background-color': t('panels.design.DesignPanel.fill'),
  'border-radius': t('panels.design.DesignPanel.radius'),
  'border-color': t('panels.design.DesignPanel.border_color'),
  'box-shadow': t('panels.design.DesignPanel.shadow'),
  'max-width': t('panels.design.DesignPanel.max_w'),
  'object-fit': t('panels.design.DesignPanel.picture_fills'),
  'aspect-ratio': t('panels.design.DesignPanel.shape'),
  opacity: t('panels.design.DesignPanel.opacity'),
  gap: t('panels.design.DesignPanel.gap'),
  width: t('panels.design.DesignPanel.width'),
  padding: t('panels.design.DesignPanel.padding'),
  margin: t('panels.design.DesignPanel.margin'),
} as const;
type Common = keyof typeof LABELS;

/** What is changed most often, by the kind of block. The rest is behind one more click. */
const WORDS: Common[] = ['font-size', 'font-weight', 'color', 'text-align', 'margin'];
const PRESSED: Common[] = ['color', 'background-color', 'padding', 'border-radius', 'font-size'];
const PICTURE: Common[] = ['width', 'aspect-ratio', 'object-fit', 'border-radius', 'margin'];
const BOX: Common[] = ['background-color', 'padding', 'gap', 'max-width', 'border-radius'];
const FIVE: Record<string, Common[]> = { text: WORDS, heading: WORDS, accordion: WORDS, link: ['color', 'font-size', 'font-weight', 'text-align', 'margin'], button: PRESSED, image: PICTURE, embed: PICTURE, video: PICTURE };
/** What changes in a state or in dark mode. */
const CHANGING: Common[] = ['color', 'background-color', 'border-color', 'box-shadow', 'opacity'];

const SHAPES = [
  { value: '1 / 1', label: t('panels.design.DesignPanel.square') },
  { value: '4 / 3', label: '4:3' },
  { value: '3 / 2', label: '3:2' },
  { value: '16 / 9', label: '16:9' },
  { value: '3 / 4', label: '3:4' },
];

/** Whether all settings are shown, for as long as this window works on pages. */
const OPEN = 'gesso-all-settings';
const wasOpen = () => {
  try {
    return localStorage.getItem(OPEN) === '1';
  } catch {
    return false;
  }
};

export function DesignPanel() {
  const { useDoc, store } = host();
  const root = useDoc(shownRoot);
  const inPart = useDoc((s) => s.page?.kind === 'part');
  const names = useNames(useDoc((s) => s.page?.siteId));
  const at = atDevice(useDoc((s) => s.device));
  const node = useDoc(shownNode);
  const also = useDoc((s) => s.also);
  const canEdit = can('edit');
  const [moment, setMoment] = useState<'' | StateName>('');
  const [night, setNight] = useState(false);
  const [Fields, setFields] = useState<Fields | null>(null);
  const [open, setOpen] = useState(wasOpen);
  const [All, setAll] = useState<More | null>(null);
  const [failed, setFailed] = useState(false);
  const dark = night && !!names?.own.dark;

  useEffect(() => {
    void loadFields().then((m) => setFields(() => m.ContentFields));
  }, []);
  useEffect(() => {
    if (open) loadMore().then((m) => setAll(() => m.More), () => setFailed(true));
  }, [open]);
  useEffect(() => setMoment(''), [node?.id]);
  // The canvas shows what is being worked on.
  useEffect(() => {
    store.set({ shown: dark || moment ? { dark, names: dark ? names : undefined, state: moment || undefined } : undefined });
  }, [dark, moment, names]);
  useEffect(() => () => store.set({ shown: undefined }), []);
  const hard = useHard(root, node?.id, names, dark);

  if (!node) return <div class="d-empty">
    <strong>{t('panels.design.DesignPanel.select_a_layer')}</strong>
    <p>{t('panels.design.DesignPanel.choose_an_element_on_the')}</p>
    <p>{t('panels.design.DesignPanel.double_click_text_on_the')}</p>
  </div>;

  const id = node.id;
  const styles = names && (node.kind === 'button' ? names.buttons : ['text', 'heading', 'link'].includes(node.kind) ? names.text : undefined);
  const worn = 'look' in node.props ? node.props.look : undefined;
  const look = styles?.find((one) => one.id === worn);
  const wears = classesOf(node);
  const classes = names?.classes.filter((one) => wears.includes(one.id)) ?? [];
  /** What the styles that it wears set, where the block says nothing itself. */
  const theirs = wornBy(node, names);
  const state = `${dark ? 'dark:' : ''}${moment && `${moment}:`}` as State;
  const base = styleAt({ style: theirs, props: {} } as typeof node, at);
  const p = styleAt(node, at);
  const now = state ? stateAt(node.style, at, state) : p;
  // Beside the values for a state are those the block has the rest of the time.
  const from: Record<string, string> = !state ? base : Object.assign({}, base, p, ...(dark && moment ? (['dark:', `${moment}:`] as State[]) : []).flatMap((one) => [stateAt(theirs, at, one), stateAt(node.style, at, one)]), stateAt(theirs, at, state));
  const own = overrides(node, `${at}${state}`);
  const write = (writes: Partial<Record<StyleName, string>>) =>
    applyStyles(id, Object.entries(writes).map(([prop, value]) => ({ prop: `${at}${state}${prop as StyleName}` as const, value })));

  /** A control, whether it is set right here, and where else it is set. */
  const cell = (label: string, props: StyleName[], field: ComponentChildren) => {
    const mine = props.filter((prop) => Object.hasOwn(node.style ?? {}, at + state + prop) && (at || state || prop in theirs));
    const also = narrower(node, at, props, state);
    return (
      <div class={mine.length ? 'd-cell is-own' : 'd-cell'}>
        {field}
        {mine.length > 0 && (
          <button type="button" class="d-link" aria-label={t('panels.design.DesignPanel.reset', { label })}
            title={at ? t('panels.design.DesignPanel.use_the_value_from_wider') : t('panels.design.DesignPanel.use_the_value_it_has')}
            onClick={() => write(Object.fromEntries(mine.map((prop) => [prop, ''])))}>
            {t('panels.design.DesignPanel.reset_2')}
          </button>
        )}
        {also.length > 0 && <small>{t('panels.design.DesignPanel.set_separately_for', { also: also.map((id) => DEVICES.find((d) => d.id === id)!.label.toLowerCase()).join(t('panels.design.DesignPanel.and')) })}</small>}
      </div>
    );
  };
  const surface: Surface = {
    value: (prop) => readProp(now, prop),
    from: (prop) => from[prop] ?? ((prop === 'color' && root && colorAround(root, id, at, names, dark ? 'dark:' : '')) || ''),
    set: write,
    takes: takenAt(state),
    sides: (label, box) => cell(label, [box, ...sideNames(box)], (
      <Spacing key={box + id + at} label={label} sides={readSides(p, box)} names={names?.space} from={readSides(from, box)} same={isLinked(node, at, box)}
        onAll={(v) => applyStyles(id, allSides(at, box, v))}
        onSide={(side, v) => applyStyles(id, oneSide(node, at, box, side, v))} />
    )),
    cell,
    names,
  };

  const moments = momentsOf(node.kind);
  const pressed = moments.some(([one]) => one === 'focus');
  // A block that nobody presses says how it changes only to those who ask for all settings.
  const changes = pressed || open || Object.keys(node.style ?? {}).some((key) => moments.some(([one]) => key.includes(one + ':')));
  const few = pressed ? 2 : 1;
  const common = state ? CHANGING : (FIVE[node.kind] ?? BOX);
  const count = Object.keys(node.style ?? {}).length;

  return (
    <fieldset key={id} class="d" disabled={!canEdit}>
      <p class="d-kind">{blockLabel(node)}</p>
      {Fields && <Fields node={node} canEdit={canEdit} />}
      {inPart && can('design') && <Leaves node={node} canEdit={canEdit} />}
      {names?.locations && can('design') && <OfLocations node={node} canEdit={canEdit} />}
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
              const chosen = styles.find((one) => one.id === v);
              applyToAll(id, (one) => (blockOf(one.kind)?.looks === blockOf(node.kind)?.looks ? wearOps(one, chosen) : []));
            }} />
          {look && <small>{can('manageAppearance') ? <a href={`?tab=Themes#${node.kind === 'button' ? 'buttons' : 'text'}`}>{t('panels.design.DesignPanel.change_everywhere', { name: look.name })}</a> : t('panels.design.DesignPanel.is_the_same_everywhere', { name: look.name })}</small>}
        </div>
      )}
      {!!names?.classes.length && (
        <div class="d-look">
          <SelectField label={t('panels.design.DesignPanel.block_style')} empty={classes.length ? t('panels.design.DesignPanel.add_another') : t('panels.design.DesignPanel.none')} value=""
            options={names.classes.filter((one) => !wears.includes(one.id)).map((one) => ({ value: one.id, label: one.name }))}
            onChange={(v) => {
              const chosen = names.classes.find((one) => one.id === v);
              if (chosen) applyToAll(id, (one) => wearOps(one, chosen, true));
            }} />
          {classes.map((one) => (
            <span class="d-worn" key={one.id}>
              {can('manageAppearance') ? <a href="?tab=Themes#blocks" title={t('panels.design.DesignPanel.change_everywhere', { name: one.name })}>{one.name}</a> : one.name}
              <button type="button" aria-label={t('panels.design.DesignPanel.take_off', { name: one.name })} onClick={() => applyToAll(id, (each) => (classesOf(each).includes(one.id) ? takeOffOps(each, one.id) : []))}>×</button>
            </span>
          ))}
        </div>
      )}
      {names?.own.dark && (
        <div class="d-states" role="group" aria-label={t('panels.design.DesignPanel.light_or_dark')}>
          {[false, true].map((value) => <button type="button" key={String(value)} aria-pressed={dark === value} onClick={() => setNight(value)}>{value ? t('panels.design.DesignPanel.dark_mode') : t('panels.design.DesignPanel.light_mode')}</button>)}
        </div>
      )}
      {changes && moments.length > 0 && <>
        <div class="d-states" role="group" aria-label={t('panels.design.DesignPanel.when_these_values_show')}>
          {[['', t('panels.design.DesignPanel.normal')] as const, ...moments.slice(0, few)].map(([value, label]) => <button type="button" key={value} aria-pressed={moment === value} onClick={() => setMoment(value)}>{label}</button>)}
          {moments.length > few && (
            <select aria-label={t('panels.design.DesignPanel.other_moments')} value={moments.slice(few).some(([one]) => one === moment) ? moment : ''} onChange={(e) => setMoment(e.currentTarget.value as StateName)}>
              <option value="">{t('panels.design.DesignPanel.other')}</option>
              {moments.slice(few).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
            </select>
          )}
        </div>
      </>}
      {state && <p class="d-about">{moment === 'hover' ? t('panels.design.DesignPanel.what_changes_while_a_visitor') : moment === 'focus' ? t('panels.design.DesignPanel.what_changes_when_a_visitor') : moment ? t('panels.design.DesignPanel.what_changes_only_then_the') : t('panels.design.DesignPanel.what_is_different_in_dark')}</p>}
      <section class="d-sec">
        {common.map((prop) => <div key={prop}>{control(surface, prop, LABELS[prop], prop === 'aspect-ratio' ? SHAPES : prop === 'box-shadow' ? [{ value: 'none', label: t('panels.design.DesignPanel.none') }] : undefined)}</div>)}
      </section>
      <button type="button" class="d-all" aria-expanded={open} onClick={() => {
        setOpen(!open);
        try {
          localStorage.setItem(OPEN, open ? '0' : '1');
        } catch {
          /* Private browsing: it is remembered until the page closes. */
        }
      }}>
        {t('panels.design.DesignPanel.all_settings')} {count > 0 && <small>{count === 1 ? t('panels.design.DesignPanel.1_is_set') : t('panels.design.DesignPanel.are_set', { count })}</small>}
      </button>
      {open && (All ? <All key={at + state} surface={surface} node={node} usual={!state && !at} styles={node.style ?? {}} shown={common} canEdit={canEdit}
        write={(writes) => applyStyles(id, Object.entries(writes).map(([prop, value]) => ({ prop: prop as StyleKey, value })))} /> : failed ? <p class="d-hint" role="alert">{t('panels.design.DesignPanel.could_not_load_them_reload')}</p> : <p class="d-note" role="status">{t('panels.design.DesignPanel.loading')}</p>)}
      </>}
    </fieldset>
  );
}
