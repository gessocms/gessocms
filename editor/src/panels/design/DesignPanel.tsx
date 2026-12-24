import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { kindLabel } from '../../canvas/kinds';
import type { StyleName } from '../../state';
import { can } from '../../state/role';
import { applyStyles } from './apply';
import { allSides, atDevice, isLinked, narrower, oneSide, overrides, sideNames, styleAt } from './breakpoints';
import { host } from './host';
import { palette } from '../../pages/themeColors';
import { ColorField, LengthField, SelectField, SpacingField } from './fields';
import { parseColor, parseShadow, readProp, readSides, serializeShadow, type Unit } from './style';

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
  { value: 'nowrap', label: 'one line' },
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
  { value: 'inherit', label: 'Inherit' },
  { value: 'system-ui, sans-serif', label: 'System' },
  { value: 'Georgia, serif', label: 'Serif' },
  { value: 'ui-monospace, monospace', label: 'Mono' },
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

type Fields = typeof import('./ContentFields').ContentFields;

function loadFields(): Promise<{ ContentFields: Fields }> {
  const url = './contentFields.js';
  return import.meta.env.DEV ? import('./ContentFields') : import(/* @vite-ignore */ url);
}

const WHERE = {
  '': 'Changes apply to every screen size.',
  'tablet:': 'Changes apply to tablets and phones, 768 px and narrower.',
  'mobile:': 'Changes apply to phones, 480 px and narrower.',
};
type Options = readonly { value: string; label: string }[];

/** Colors of the site theme, to show what a block that follows it looks like. */
function useTheme(siteId: string | undefined): Record<string, string> {
  const [colors, setColors] = useState<Record<string, string>>({});
  useEffect(() => {
    if (!siteId) return;
    const c = new AbortController();
    fetch('/api/editor/sites/' + encodeURIComponent(siteId) + '/appearance', { signal: c.signal })
      .then((r) => (r.ok ? r.json() : null))
      .then((doc) => doc && setColors(palette(doc.theme ?? { ink: '', paper: '' })))
      .catch(() => {});
    return () => c.abort();
  }, [siteId]);
  return colors;
}

export function DesignPanel() {
  const { useDoc, findNode } = host();
  const selection = useDoc((s) => s.selection);
  const root = useDoc((s) => s.page?.root);
  const theme = useTheme(useDoc((s) => s.page?.siteId));
  const at = atDevice(useDoc((s) => s.device));
  const node = root && selection ? findNode(root, selection) : undefined;
  const canEdit = can('edit');
  const [linked, setLinked] = useState({ padding: true, margin: true });
  const [Fields, setFields] = useState<Fields | null>(null);

  useEffect(() => {
    void loadFields().then((m) => setFields(() => m.ContentFields));
  }, []);

  useEffect(() => {
    setLinked({ padding: true, margin: true });
  }, [node?.id, at]);

  if (!node) return <div class="d-empty">
    <strong>Select a layer</strong>
    <p>Choose an element on the canvas or in Layers to adjust its layout, color and typography.</p>
    <p>Double-click text on the canvas to edit it.</p>
  </div>;

  const id = node.id;
  const p = styleAt(node, at);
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
            aria-label={'Reset ' + label}
            title="Use the value from wider screens"
            onClick={() => applyStyles(id, mine.map((n) => ({ prop: `${at}${n}`, value: '' })))}
          >
            Reset
          </button>
        )}
        {also.length > 0 && <small>Set separately for {also.join(' and ')}</small>}
      </div>
    );
  };
  const length = (label: string, prop: StyleName, units?: readonly Unit[]) =>
    cell(label, [prop], <LengthField label={label} units={units} fallback={units && ''} value={readProp(p, prop)} onChange={(v) => set(prop, v)} />);
  const select = (label: string, prop: StyleName, options: Options) =>
    cell(label, [prop], <SelectField label={label} options={options} value={readProp(p, prop)} onChange={(v) => set(prop, v)} />);
  const color = (label: string, prop: StyleName) =>
    cell(label, [prop], <ColorField label={label} theme={theme} value={readProp(p, prop)} onChange={(v) => {
      if (!v.trim() || parseColor(v)) set(prop, v);
    }} />);
  const spacing = (label: string, box: 'padding' | 'margin') => {
    const sides = readSides(p, box);
    return cell(label, [box, ...sideNames(box)], (
      <SpacingField
        label={label}
        sides={sides}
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

  const textLayer = ['text', 'heading', 'link', 'button'].includes(node.kind);
  const typography = (
    <details class="d-sec" open={textLayer}>
      <summary>Typography</summary>
      {select('Font', 'font-family', FONTS)}
      {length('Font size', 'font-size')}
      {select('Weight', 'font-weight', WEIGHTS)}
      {length('Line height', 'line-height', ['', 'px', '%', 'rem', 'em'])}
      {length('Tracking', 'letter-spacing')}
      {select('Alignment', 'text-align', ALIGNS)}
      {color('Text color', 'color')}
    </details>
  );

  return (
    <fieldset key={id} class="d" disabled={!canEdit}>
      <p class="d-kind">{kindLabel(node.kind)}</p>
      {Fields && <Fields node={node} canEdit={canEdit} />}
      {/* The look of a shared part is that of its blocks. */}
      {node.kind !== 'part' && <>
      <div class="d-at">
        <p>{WHERE[at]}</p>
        {own.length > 0 && (
          <button type="button" class="d-link" onClick={() => applyStyles(id, own.map((prop) => ({ prop, value: '' })))}>
            Reset all {own.length}
          </button>
        )}
      </div>
      {textLayer && typography}
      <details class="d-sec" open={!textLayer && node.kind !== 'image'}>
        <summary>Layout</summary>
        {select('Display', 'display', DISPLAY)}
        {select('Direction', 'flex-direction', FLEX_DIR)}
        {select('Wrap', 'flex-wrap', WRAP)}
        {length('Gap', 'gap')}
        {select('Align', 'align-items', ALIGN)}
        {select('Justify', 'justify-content', JUSTIFY)}
      </details>

      <details class="d-sec" open>
        <summary>Spacing</summary>
        {spacing('Padding', 'padding')}
        {spacing('Margin', 'margin')}
      </details>

      <details class="d-sec" open={node.kind === 'image'}>
        <summary>Size</summary>
        {length('Width', 'width')}
        {length('Height', 'height')}
        {length('Min W', 'min-width')}
        {length('Min H', 'min-height')}
        {length('Max W', 'max-width')}
        {length('Max H', 'max-height')}
      </details>

      {!textLayer && typography}

      <details class="d-sec">
        <summary>Background</summary>
        {color('Fill', 'background-color')}
      </details>

      <details class="d-sec">
        <summary>Border</summary>
        {length('Border width', 'border-width')}
        {select('Style', 'border-style', BORDERS)}
        {color('Border color', 'border-color')}
        {length('Radius', 'border-radius')}
      </details>

      <details class="d-sec">
        <summary>Effects</summary>
        {cell('Shadow', ['box-shadow'], (
          <div>
            <LengthField label="Shadow X" value={shadow.x} onChange={(v) => setShadow({ ...shadow, x: v })} />
            <LengthField label="Shadow Y" value={shadow.y} onChange={(v) => setShadow({ ...shadow, y: v })} />
            <LengthField label="Blur" value={shadow.blur} onChange={(v) => setShadow({ ...shadow, blur: v })} />
            <LengthField label="Spread" value={shadow.spread} onChange={(v) => setShadow({ ...shadow, spread: v })} />
            <ColorField label="Shadow" theme={theme} value={shadow.color} onChange={(v) => setShadow({ ...shadow, color: v })} />
            <label class="d-row">
              <span>Inset</span>
              <input
                type="checkbox"
                aria-label="Inset shadow"
                checked={shadow.inset}
                onChange={(e) => setShadow({ ...shadow, inset: e.currentTarget.checked })}
              />
            </label>
          </div>
        ))}
        {cell('Opacity', ['opacity'], (
          <label class="d-row">
            <span>Opacity</span>
            <input
              data-doc-input
              aria-label="Opacity"
              inputMode="decimal"
              value={readProp(p, 'opacity')}
              maxLength={8}
              onInput={(e) => set('opacity', e.currentTarget.value)}
            />
          </label>
        ))}
      </details>
      </>}
    </fieldset>
  );
}
