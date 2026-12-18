import { useEffect, useState } from 'preact/hooks';
import type { Node, StyleName } from '../../state';
import { applyStyle, applyStyles } from './apply';
import { host } from './host';
import { ColorField, LengthField, SelectField, SpacingField } from './fields';
import {
  parseColor,
  parseShadow,
  readProp,
  readSides,
  serializeShadow,
  sidesEqual,
  type Side,
} from './style';

const DISPLAY = [
  { value: 'block', label: 'block' },
  { value: 'flex', label: 'flex' },
  { value: 'grid', label: 'grid' },
  { value: 'inline', label: 'inline' },
  { value: 'inline-flex', label: 'inline-flex' },
  { value: 'none', label: 'none' },
];
const FLEX_DIR = [
  { value: 'row', label: 'row' },
  { value: 'column', label: 'column' },
  { value: 'row-reverse', label: 'row-reverse' },
  { value: 'column-reverse', label: 'column-reverse' },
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

function padProp(side: Side): StyleName {
  switch (side) {
    case 'top':
      return 'padding-top';
    case 'right':
      return 'padding-right';
    case 'bottom':
      return 'padding-bottom';
    case 'left':
      return 'padding-left';
  }
}

function marProp(side: Side): StyleName {
  switch (side) {
    case 'top':
      return 'margin-top';
    case 'right':
      return 'margin-right';
    case 'bottom':
      return 'margin-bottom';
    case 'left':
      return 'margin-left';
  }
}

function linkedDefault(node: Node, kind: 'padding' | 'margin'): boolean {
  const s = readSides(node.style ?? {}, kind);
  return !(s.top || s.right || s.bottom || s.left) || sidesEqual(s);
}

export function DesignPanel() {
  const { useDoc, findNode } = host();
  const selection = useDoc((s) => s.selection);
  const root = useDoc((s) => s.page?.root);
  const node = root && selection ? findNode(root, selection) : undefined;
  const canEdit = host().role === 'owner' || host().role === 'editor';
  const [padLink, setPadLink] = useState(true);
  const [marLink, setMarLink] = useState(true);
  const [Fields, setFields] = useState<Fields | null>(null);

  useEffect(() => {
    void loadFields().then((m) => setFields(() => m.ContentFields));
  }, []);

  useEffect(() => {
    if (!node) return;
    setPadLink(linkedDefault(node, 'padding'));
    setMarLink(linkedDefault(node, 'margin'));
  }, [node?.id]);

  if (!node) return <div class="d-empty">
    <strong>Select a layer</strong>
    <p>Choose an element on the canvas or in Layers to adjust its layout, color and typography.</p>
    <p>Double-click text on the canvas to edit it.</p>
  </div>;

  const id = node.id;
  const p = node.style ?? {};
  const pad = readSides(p, 'padding');
  const mar = readSides(p, 'margin');
  const shadow = parseShadow(readProp(p, 'box-shadow')) ?? {
    inset: false,
    x: '',
    y: '',
    blur: '',
    spread: '',
    color: '',
  };

  const set = (prop: StyleName, value: string) => applyStyle(id, prop, value);
  const color = (prop: StyleName, value: string) => {
    if (!value.trim() || parseColor(value)) set(prop, value);
  };

  const setLinked = (kind: 'padding' | 'margin', link: boolean) => {
    const sides = kind === 'padding' ? pad : mar;
    const sh: StyleName = kind;
    const long: StyleName[] =
      kind === 'padding'
        ? ['padding-top', 'padding-right', 'padding-bottom', 'padding-left']
        : ['margin-top', 'margin-right', 'margin-bottom', 'margin-left'];
    if (link) {
      applyStyles(id, [{ prop: sh, value: sides.top }, ...long.map((prop) => ({ prop, value: '' }))]);
      if (kind === 'padding') setPadLink(true);
      else setMarLink(true);
    } else {
      applyStyles(id, [
        { prop: sh, value: '' },
        ...long.map((prop, i) => ({
          prop,
          value: [sides.top, sides.right, sides.bottom, sides.left][i] ?? '',
        })),
      ]);
      if (kind === 'padding') setPadLink(false);
      else setMarLink(false);
    }
  };

  const setShadow = (next: typeof shadow) => {
    const has = next.x || next.y || next.blur || next.spread || next.color;
    set('box-shadow', has ? serializeShadow(next) : '');
  };

  const textLayer = ['text', 'heading', 'link', 'button'].includes(node.kind);
  const typography = (
      <details class="d-sec" open={textLayer}>
        <summary>Typography</summary>
        <SelectField
          label="Font"
          value={readProp(p, 'font-family')}
          options={FONTS}
          onChange={(v) => set('font-family', v)}
        />
        <LengthField label="Font size" value={readProp(p, 'font-size')} onChange={(v) => set('font-size', v)} />
        <SelectField
          label="Weight"
          value={readProp(p, 'font-weight')}
          options={WEIGHTS}
          onChange={(v) => set('font-weight', v)}
        />
        <LengthField label="Line height" units={['', 'px', '%', 'rem']} fallback="" value={readProp(p, 'line-height')} onChange={(v) => set('line-height', v)} />
        <LengthField
          label="Tracking"
          value={readProp(p, 'letter-spacing')}
          onChange={(v) => set('letter-spacing', v)}
        />
        <SelectField
          label="Alignment"
          value={readProp(p, 'text-align')}
          options={ALIGNS}
          onChange={(v) => set('text-align', v)}
        />
        <ColorField label="Text color" value={readProp(p, 'color')} onChange={(v) => color('color', v)} />
      </details>
  );

  return (
    <fieldset key={id} class="d" disabled={!canEdit}>
      <p class="d-kind">{node.kind === 'collection-list' ? 'collection list' : node.kind}</p>
      {Fields && <Fields node={node} canEdit={canEdit} />}
      {textLayer && typography}
      <details class="d-sec" open={!textLayer && node.kind !== 'image'}>
        <summary>Layout</summary>
        <SelectField label="Display" value={readProp(p, 'display')} options={DISPLAY} onChange={(v) => set('display', v)} />
        <SelectField
          label="Direction"
          value={readProp(p, 'flex-direction')}
          options={FLEX_DIR}
          onChange={(v) => set('flex-direction', v)}
        />
        <LengthField label="Gap" value={readProp(p, 'gap')} onChange={(v) => set('gap', v)} />
        <SelectField
          label="Align"
          value={readProp(p, 'align-items')}
          options={ALIGN}
          onChange={(v) => set('align-items', v)}
        />
        <SelectField
          label="Justify"
          value={readProp(p, 'justify-content')}
          options={JUSTIFY}
          onChange={(v) => set('justify-content', v)}
        />
      </details>

      <details class="d-sec" open>
        <summary>Spacing</summary>
        <SpacingField
          label="Padding"
          sides={pad}
          linked={padLink}
          onLinked={(v) => setLinked('padding', v)}
          onAll={(v) =>
            applyStyles(id, [
              { prop: 'padding', value: v },
              { prop: 'padding-top', value: '' },
              { prop: 'padding-right', value: '' },
              { prop: 'padding-bottom', value: '' },
              { prop: 'padding-left', value: '' },
            ])
          }
          onSide={(side, v) => applyStyles(id, [{ prop: 'padding', value: '' }, { prop: padProp(side), value: v }])}
        />
        <SpacingField
          label="Margin"
          sides={mar}
          linked={marLink}
          onLinked={(v) => setLinked('margin', v)}
          onAll={(v) =>
            applyStyles(id, [
              { prop: 'margin', value: v },
              { prop: 'margin-top', value: '' },
              { prop: 'margin-right', value: '' },
              { prop: 'margin-bottom', value: '' },
              { prop: 'margin-left', value: '' },
            ])
          }
          onSide={(side, v) => applyStyles(id, [{ prop: 'margin', value: '' }, { prop: marProp(side), value: v }])}
        />
      </details>

      <details class="d-sec" open={node.kind === 'image'}>
        <summary>Size</summary>
        <LengthField label="Width" value={readProp(p, 'width')} onChange={(v) => set('width', v)} />
        <LengthField label="Height" value={readProp(p, 'height')} onChange={(v) => set('height', v)} />
        <LengthField label="Min W" value={readProp(p, 'min-width')} onChange={(v) => set('min-width', v)} />
        <LengthField label="Min H" value={readProp(p, 'min-height')} onChange={(v) => set('min-height', v)} />
        <LengthField label="Max W" value={readProp(p, 'max-width')} onChange={(v) => set('max-width', v)} />
        <LengthField label="Max H" value={readProp(p, 'max-height')} onChange={(v) => set('max-height', v)} />
      </details>

      {!textLayer && typography}

      <details class="d-sec">
        <summary>Background</summary>
        <ColorField
          label="Fill"
          value={readProp(p, 'background-color')}
          onChange={(v) => color('background-color', v)}
        />
      </details>

      <details class="d-sec">
        <summary>Border</summary>
        <LengthField label="Border width" value={readProp(p, 'border-width')} onChange={(v) => set('border-width', v)} />
        <SelectField
          label="Style"
          value={readProp(p, 'border-style')}
          options={BORDERS}
          onChange={(v) => set('border-style', v)}
        />
        <ColorField label="Border color" value={readProp(p, 'border-color')} onChange={(v) => color('border-color', v)} />
        <LengthField label="Radius" value={readProp(p, 'border-radius')} onChange={(v) => set('border-radius', v)} />
      </details>

      <details class="d-sec">
        <summary>Effects</summary>
        <LengthField label="Shadow X" value={shadow.x} onChange={(v) => setShadow({ ...shadow, x: v })} />
        <LengthField label="Shadow Y" value={shadow.y} onChange={(v) => setShadow({ ...shadow, y: v })} />
        <LengthField label="Blur" value={shadow.blur} onChange={(v) => setShadow({ ...shadow, blur: v })} />
        <LengthField label="Spread" value={shadow.spread} onChange={(v) => setShadow({ ...shadow, spread: v })} />
        <ColorField label="Shadow" value={shadow.color} onChange={(v) => setShadow({ ...shadow, color: v })} />
        <label class="d-row">
          <span>Inset</span>
          <input
            type="checkbox"
            aria-label="Inset shadow"
            checked={shadow.inset}
            onChange={(e) => setShadow({ ...shadow, inset: e.currentTarget.checked })}
          />
        </label>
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
      </details>
    </fieldset>
  );
}
