import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf } from '../../api/message';
import { blockOf } from '../../blocks/registry';
import { makeBlock } from '../../layers/blocks';
import { idFor, withOne } from '../../look/names';
import { changeNames } from '../../look/site';
import { loadMediaPicker } from '../../media/load';
import type { Node, Op, StyleKey, StyleName } from '../../state';
import { can } from '../../state/role';
import { announce } from '../../ui/notice';
import { classesOf, styleOps } from './apply';
import { control, type Surface } from './controls';
import { BEHIND, FILTERS, GradientField, LineField, MOVES, NumberField, PartsField, readParts, ShadowField } from './effects';
import { SelectField } from './fields';
import { host } from './host';
import { t } from '../../words';

export { GradientField, ShadowField };

type Options = readonly { value: string; label: string }[];
type Line = [prop: StyleName, label: string, options?: Options];

/** Sections that were opened stay open for the next block. */
const opened = new Set<string>();

function Section({ title, used, children }: { title: string; used: boolean; children: ComponentChildren }) {
  return (
    <details class="d-sec" open={opened.has(title)} onToggle={(e) => (e.currentTarget.open ? opened.add(title) : opened.delete(title))}>
      <summary>{title}{used && <span class="d-used"> · {t('panels.design.More.set')}</span>}</summary>
      {children}
    </details>
  );
}

const plain = (...values: string[]): Options => values.map((value) => ({ value, label: value }));
const COLUMNS: Options = [2, 3, 4, 5, 6].map((n) => ({ value: `repeat(${n}, minmax(0, 1fr))`, label: t('panels.design.More.equal_columns', { n }) }));
const FITTING: Options = [{ value: 'repeat(auto-fit, minmax(min(240px, 100%), 1fr))', label: t('panels.design.More.as_many_as_fit') }];
const PLACES: Options = [
  { value: 'span 2', label: t('panels.design.More.over_2') },
  { value: 'span 3', label: t('panels.design.More.over_3') },
];
const EVERY: Options = [{ value: '1 / -1', label: t('panels.design.More.over_all_of_them') }];
const SPOTS: Options = [
  { value: 'center', label: t('panels.design.More.middle') },
  { value: 'top', label: t('panels.design.More.top') },
  { value: 'bottom', label: t('panels.design.More.bottom') },
  { value: 'left', label: t('panels.design.More.left') },
  { value: 'right', label: t('panels.design.More.right') },
];
const POSITIONS: Options = [
  { value: 'static', label: t('panels.design.More.in_the_flow') },
  { value: 'relative', label: t('panels.design.More.moved_from_its_place') },
  { value: 'absolute', label: t('panels.design.More.over_its_box') },
  { value: 'sticky', label: t('panels.design.More.stays_while_scrolling') },
  { value: 'fixed', label: t('panels.design.More.fixed_to_the_window') },
];
const SPEEDS: Options = [
  { value: t('panels.design.More.all_150ms_ease'), label: t('panels.design.More.quickly') },
  { value: t('panels.design.More.all_300ms_ease'), label: t('panels.design.More.calmly') },
  { value: t('panels.design.More.all_600ms_ease'), label: t('panels.design.More.slowly') },
  { value: 'none', label: t('panels.design.More.at_once') },
];
const SHAPES: Options = [
  { value: '1 / 1', label: t('panels.design.DesignPanel.square') }, { value: '4 / 3', label: '4:3' }, { value: '3 / 2', label: '3:2' }, { value: '16 / 9', label: '16:9' }, { value: '3 / 4', label: '3:4' },
];
/** Where a block comes from when it scrolls into view. Small moves: it is read, not watched. */
const ENTRANCES: { id: string; label: string; opacity: string; transform?: string }[] = [
  { id: 'fade', label: t('panels.design.More.fades_in'), opacity: '0' },
  { id: 'rise', label: t('panels.design.More.rises'), opacity: '0', transform: 'translateY(24px)' },
  { id: 'start', label: t('panels.design.More.from_the_left'), opacity: '0', transform: 'translateX(-24px)' },
  { id: 'end', label: t('panels.design.More.from_the_right'), opacity: '0', transform: 'translateX(24px)' },
  { id: 'grow', label: t('panels.design.More.grows'), opacity: '0', transform: 'scale(0.94)' },
];
const SIDES: { value: StyleName; label: string }[] = [
  { value: 'border-top', label: t('panels.design.More.top') },
  { value: 'border-right', label: t('panels.design.More.right') },
  { value: 'border-bottom', label: t('panels.design.More.bottom') },
  { value: 'border-left', label: t('panels.design.More.left') },
  { value: 'outline', label: t('panels.design.More.around_it_outside') },
];

/** Every other setting of a block, or of a style of the site when there is no `node`. */
export function More({ surface, node, usual, styles, write, shown = [], canEdit = true }: {
  surface: Surface;
  node?: Node;
  /** No state and not only in dark mode. */
  usual: boolean;
  /** Everything it says, also at other moments. */
  styles: Partial<Record<string, string>>;
  write: (writes: Partial<Record<StyleKey, string>>) => void;
  /** Has its place above. */
  shown?: readonly StyleName[];
  canEdit?: boolean;
}) {
  const [side, setSide] = useState<StyleName>('border-top');
  const here: Surface = { ...surface, takes: (prop) => surface.takes(prop) && !shown.includes(prop) };
  const { value, from } = surface;
  const now = (prop: StyleName) => value(prop) || from(prop);
  const names = surface.names ?? {};
  const cell = (label: string, prop: StyleName, field: ComponentChildren) => here.takes(prop) && (surface.cell ? surface.cell(label, [prop], field) : field);
  const change = (prop: StyleName) => (next: string) => surface.set({ [prop]: next });
  /** A section with those settings that there are at this moment. */
  const section = (title: string, lines: (Line | false)[], extra: { props: StyleName[]; field: ComponentChildren }[] = []) => {
    const all = lines.filter((line): line is Line => !!line && here.takes(line[0]));
    const more = extra.filter(({ props, field }) => field && props.some(here.takes));
    if (!all.length && !more.length) return null;
    const props = [...all.map(([prop]) => prop), ...more.flatMap((one) => one.props)];
    return (
      <Section title={title} used={props.some((prop) => !!value(prop))}>
        {all.map(([prop, label, options]) => <div key={prop}>{control(here, prop, label, options)}</div>)}
        {more.map(({ props, field }) => <div key={props[0]}>{field}</div>)}
      </Section>
    );
  };
  const display = now('display');
  const lined = /underline|line-through|overline/.test(now('text-decoration'));
  const placed = !/^(|static)$/.test(now('position'));
  const parts = (prop: StyleName, label: string, list: typeof FILTERS) => ({
    props: [prop],
    field: cell(label, prop, readParts(value(prop), list) ? <PartsField parts={list} value={value(prop)} from={from(prop)} onChange={change(prop)} /> : control(here, prop, label)),
  });
  const entrance = ENTRANCES.find((one) => styles['enter:opacity'] === one.opacity && (styles['enter:transform'] ?? '') === (one.transform ?? '') && !styles['enter:filter']);
  const enters = ['opacity', 'transform', 'filter'].some((prop) => styles['enter:' + prop]);

  return (
    <div class="d-more">
      {node && usual && canEdit && <OwnStyle node={node} />}
      {section(t('panels.design.DesignPanel.typography'), [
        ['font-family', t('panels.design.DesignPanel.font')],
        ['font-size', t('panels.design.DesignPanel.font_size')],
        ['font-weight', t('panels.design.DesignPanel.weight')],
        ['color', t('panels.design.DesignPanel.text_color')],
        ['line-height', t('panels.design.DesignPanel.line_height')],
        ['letter-spacing', t('panels.design.DesignPanel.tracking')],
        ['text-align', t('panels.design.DesignPanel.alignment')],
        ['text-transform', t('panels.design.More.capitals')],
        ['font-style', t('panels.design.More.slant')],
        ['text-decoration', t('panels.design.DesignPanel.line')],
        lined && ['text-decoration-color', t('panels.design.effects.line_color')],
        lined && ['text-decoration-style', t('panels.design.effects.line_style')],
        lined && ['text-decoration-thickness', t('panels.design.effects.line_width')],
        lined && ['text-underline-offset', t('panels.design.More.space_to_the_line')],
        ['text-wrap', t('panels.design.More.line_breaks')],
        ['hyphens', t('panels.design.More.hyphens')],
        ['font-variant-numeric', t('panels.design.More.figures')],
      ], [{ props: ['text-shadow'], field: cell(t('panels.design.More.text_shadow'), 'text-shadow', <ShadowField text label={t('panels.design.More.text_shadow')} colors={names.colors} value={value('text-shadow')} from={from('text-shadow')} onChange={change('text-shadow')} />) }])}
      {section(t('panels.design.DesignPanel.layout'), [
        ['display', t('panels.design.DesignPanel.display')],
        !/grid|block/.test(display) && ['flex-direction', t('panels.design.DesignPanel.direction')],
        !/grid|block/.test(display) && ['flex-wrap', t('panels.design.DesignPanel.wrap')],
        /grid/.test(display) && ['grid-template-columns', t('panels.design.More.columns'), [...COLUMNS, ...FITTING]],
        /grid/.test(display) && ['grid-template-rows', t('panels.design.More.rows')],
        /grid/.test(display) && ['grid-auto-flow', t('panels.design.More.fill_order')],
        ['gap', t('panels.design.DesignPanel.gap')],
        ['align-items', t('panels.design.DesignPanel.align')],
        /grid/.test(display) && ['justify-items', t('panels.design.More.align_sideways')],
        ['justify-content', t('panels.design.DesignPanel.justify')],
        ['align-content', t('panels.design.More.align_lines')],
      ])}
      {section(t('panels.design.More.place_in_its_box'), [
        ['align-self', t('panels.design.DesignPanel.align')],
        ['justify-self', t('panels.design.More.align_sideways')],
        ['grid-column', t('panels.design.More.columns_it_takes'), [...PLACES, ...EVERY]],
        ['grid-row', t('panels.design.More.rows_it_takes'), PLACES],
        ['flex-grow', t('panels.design.More.takes_free_space'), plain('0', '1', '2')],
        ['flex-shrink', t('panels.design.More.may_shrink'), plain('0', '1')],
        ['order', t('panels.design.More.order')],
      ])}
      {section(t('panels.design.DesignPanel.spacing'), [
        ['padding', t('panels.design.DesignPanel.padding')],
        ['margin', t('panels.design.DesignPanel.margin')],
      ])}
      {section(t('panels.design.DesignPanel.size'), [
        ['width', t('panels.design.DesignPanel.width')],
        ['height', t('panels.design.DesignPanel.height')],
        ['min-width', t('panels.design.DesignPanel.min_w')],
        ['min-height', t('panels.design.DesignPanel.min_h')],
        ['max-width', t('panels.design.DesignPanel.max_w')],
        ['max-height', t('panels.design.DesignPanel.max_h')],
        ['aspect-ratio', t('panels.design.DesignPanel.shape'), SHAPES],
        ['object-fit', t('panels.design.DesignPanel.picture_fills')],
        ['object-position', t('panels.design.More.part_that_stays_visible'), SPOTS],
        ['overflow', t('panels.design.More.what_does_not_fit')],
      ])}
      {section(t('panels.design.DesignPanel.background'), [
        ['background-color', t('panels.design.DesignPanel.fill')],
      ], [
        { props: ['background-image'], field: cell(t('panels.design.More.gradient'), 'background-image', <GradientField label={t('panels.design.More.gradient')} names={names.gradient} colors={names.colors} value={value('background-image')} from={from('background-image')} onChange={change('background-image')} />) },
        { props: ['background-size', 'background-position', 'background-repeat'], field: !/^(|none)$/.test(now('background-image')) && <>
          {control(here, 'background-size', t('panels.design.More.background_size'), plain('cover', 'contain', 'auto'))}
          {control(here, 'background-position', t('panels.design.More.background_place'), SPOTS)}
          {control(here, 'background-repeat', t('panels.design.More.background_repeats'), plain('no-repeat', 'repeat', 'repeat-x', 'repeat-y'))}
          <p class="d-note">{t('panels.design.More.look_whether_the_text_on')}</p>
        </> },
        { props: ['background-image'], field: node && usual && blockOf(node.kind)?.box && node.kind !== 'collection-list' && <PictureBehind node={node} /> },
      ])}
      {section(t('panels.design.DesignPanel.border'), [
        ['border-width', t('panels.design.DesignPanel.border_width')],
        ['border-style', t('panels.design.DesignPanel.style')],
        ['border-color', t('panels.design.DesignPanel.border_color')],
        ['border-radius', t('panels.design.DesignPanel.radius')],
        !!now('outline') && ['outline-offset', t('panels.design.More.space_to_the_outline')],
      ], [{
        props: SIDES.map((one) => one.value),
        field: <div class="d-part" role="group" aria-label={t('panels.design.More.line_on_one_side')}>
          <label class="d-row"><span>{t('panels.design.More.line_on_one_side')}</span>
            <select class="g-select" aria-label={t('panels.design.More.line_on_one_side')} value={side} onChange={(e) => setSide(e.currentTarget.value as StyleName)}>
              {SIDES.filter((one) => here.takes(one.value)).map((one) => <option key={one.value} value={one.value}>{one.label}{value(one.value) ? ' ·' : ''}</option>)}
            </select>
          </label>
          {here.takes(side) && <LineField key={side} colors={names.colors} value={value(side)} onChange={change(side)} />}
        </div>,
      }])}
      {section(t('panels.design.More.position'), [
        ['position', t('panels.design.More.position'), POSITIONS],
        placed && ['top', t('panels.design.More.from_the_top')],
        placed && ['right', t('panels.design.More.from_the_right_side')],
        placed && ['bottom', t('panels.design.More.from_the_bottom')],
        placed && ['left', t('panels.design.More.from_the_left_side')],
        ['isolation', t('panels.design.More.layers_inside')],
      ], [{ props: ['z-index'], field: cell(t('panels.design.More.layer'), 'z-index', <NumberField label={t('panels.design.More.layer')} value={value('z-index')} from={from('z-index') || '0'} onChange={(v) => /^(-?\d{1,4})?$/.test(v) && change('z-index')(v)} />) }])}
      {section(t('panels.design.DesignPanel.effects'), [
        ['opacity', t('panels.design.DesignPanel.opacity')],
        ['mix-blend-mode', t('panels.design.More.mixes_with_what_is_behind')],
      ], [
        { props: ['box-shadow'], field: cell(t('panels.design.DesignPanel.shadow'), 'box-shadow', <ShadowField label={t('panels.design.DesignPanel.shadow')} names={names.shadow} colors={names.colors} value={value('box-shadow')} from={from('box-shadow')} onChange={change('box-shadow')} />) },
        parts('filter', t('panels.design.More.filter'), FILTERS),
        parts('backdrop-filter', t('panels.design.effects.blur_what_is_behind'), BEHIND),
      ])}
      {section(t('panels.design.More.movement'), [
        ['transition', t('panels.design.More.changes_happen'), SPEEDS],
        !!now('transform') && ['transform-origin', t('panels.design.More.turns_around'), SPOTS],
        ['cursor', t('panels.design.More.pointer')],
      ], [
        parts('transform', t('panels.design.More.movement'), MOVES),
        { props: ['transition'], field: usual && <div class={enters ? 'd-cell is-own' : 'd-cell'}><SelectField label={t('panels.design.More.comes_into_view')} empty={t('panels.design.More.without_movement')} value={entrance?.id ?? (enters ? t('panels.design.More.in_a_way_of_its') : '')}
          options={ENTRANCES.map(({ id, label }) => ({ value: id, label }))}
          onChange={(id) => {
            const next = ENTRANCES.find((one) => one.id === id);
            write({ 'enter:opacity': next?.opacity ?? '', 'enter:transform': next?.transform ?? '', 'enter:filter': '' });
          }} /></div> },
      ])}
    </div>
  );
}

/** Make a block style out of what a block says, for others to wear too. */
function OwnStyle({ node }: { node: Node }) {
  const [name, setName] = useState<string>();
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);
  const style = Object.fromEntries(Object.entries(node.style ?? {}).filter((one): one is [string, string] => typeof one[1] === 'string'));
  if (!can('manageAppearance') || !Object.keys(style).length) return null;
  const { store } = host();
  const make = async () => {
    const site = store.getState().page?.siteId;
    if (!site || !name?.trim() || busy) return;
    setBusy(true);
    setProblem('');
    let id = '';
    try {
      await changeNames(site, (names) => {
        id = idFor(name, [...names.text, ...names.buttons, ...names.classes].map((one) => one.id));
        return withOne(names.own, 'classes', id, { id, name: name.trim(), style });
      });
      store.apply([
        { op: 'set', id: node.id, prop: 'classes', value: [...classesOf(node), id].join(' ') } as Op,
        ...Object.keys(style).map((prop): Op => ({ op: 'unset_style', id: node.id, prop: prop as StyleKey })),
      ]);
      announce(t('panels.design.More.every_block_can_wear_it', { name: name.trim() }));
      setName(undefined);
    } catch (cause) {
      setProblem(messageOf(cause));
    }
    setBusy(false);
  };
  if (name === undefined) return <button type="button" class="d-link d-make" onClick={() => setName('')}>{t('panels.design.More.make_a_block_style_from')}</button>;
  return (
    <div class="d-part" role="group" aria-label={t('panels.design.More.make_a_block_style_from')}>
      <label class="d-row"><span>{t('panels.design.More.name')}</span>
        <input data-doc-input ref={(el) => { if (name === '') el?.focus(); }} value={name} maxLength={40} placeholder={t('panels.design.More.such_as_card')} onInput={(e) => setName(e.currentTarget.value)}
          onKeyDown={(e) => { if (e.key === 'Enter') void make(); if (e.key === 'Escape') setName(undefined); }} />
      </label>
      {problem && <p class="d-hint" role="alert">{problem}</p>}
      <button type="button" class="g-button" disabled={!name.trim() || busy} onClick={() => void make()}>{t('panels.design.More.make_it')}</button>{' '}
      <button type="button" class="g-button g-button--ghost" onClick={() => setName(undefined)}>{t('panels.design.More.cancel')}</button>
    </div>
  );
}

const STRETCHED = { position: 'absolute', top: '0', right: '0', bottom: '0', left: '0', width: '100%', height: '100%', margin: '0', 'object-fit': 'cover', 'z-index': '-1' };

type Picker = typeof import('../../media/MediaPicker').MediaPicker;

/** A picture that fills a box behind its content, and how dark it is. */
function PictureBehind({ node }: { node: Node }) {
  const [Media, open] = useState<Picker | null>(null);
  const { store } = host();
  const picture = node.children.find((child) => child.kind === 'image' && child.style?.position === 'absolute');
  const darker = Number(readParts(picture?.style?.filter ?? '', FILTERS)?.brightness ?? 100);
  const cssOf = (writes: Partial<Record<StyleKey, string>>) => styleOps(node, Object.entries(writes).map(([prop, value]) => ({ prop: prop as StyleKey, value })), () => true);
  const put = (src: string) => {
    if (picture) return store.apply([{ op: 'set', id: picture.id, prop: 'src', value: src } as Op]);
    const made = { ...makeBlock('image'), props: { src, decorative: true }, style: { ...STRETCHED, filter: 'brightness(60%)' } } as Node;
    store.apply([{ op: 'insert', parent: node.id, index: 0, node: made }, ...cssOf({ position: node.style?.position ?? 'relative', isolation: 'isolate', color: node.style?.color ?? '#ffffff' })]);
  };
  return <>
    <button type="button" class="g-button" onClick={() => void loadMediaPicker().then((m) => open(() => m.MediaPicker), (cause) => announce(messageOf(cause)))}>{picture ? t('panels.design.More.change_the_picture_behind_it') : t('panels.design.More.put_a_picture_behind_it')}</button>
    {picture && <>
      <p class="d-note">{t('panels.design.More.look_whether_the_text_on')}</p>
      <NumberField label={t('panels.design.effects.brightness')} unit="%" step={5} value={String(darker)} onChange={(v) => {
        const number = Math.min(Math.max(Math.round(Number(v)), 5), 200);
        store.apply([number === 100 || !v ? { op: 'unset_style', id: picture.id, prop: 'filter' } : { op: 'set_style', id: picture.id, prop: 'filter', value: `brightness(${number}%)` }]);
      }} />
      <button type="button" class="d-link" onClick={() => store.apply([{ op: 'remove', id: picture.id }])}>{t('panels.design.More.take_the_picture_away')}</button>
    </>}
    {Media && <Media onPick={(image) => { put(image.src); open(null); }} onClose={() => open(null)} />}
  </>;
}
