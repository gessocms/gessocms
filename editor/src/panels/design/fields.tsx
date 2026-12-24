import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import {
  SIDES,
  THEME_COLORS,
  UNITS,
  bumpLength,
  numOf,
  parseColor,
  parseLength,
  stepFor,
  themeColor,
  toColorInput,
  unitOf,
  withUnit,
  type Side,
  type Sides,
  type Unit,
} from './style';
import { t } from '../../words';

export function SelectField({
  label,
  value,
  options,
  onChange,
  disabled,
  empty = '—',
}: {
  label: string;
  value: string;
  options: readonly { value: string; label: string }[];
  empty?: string;
  onChange: (v: string) => void;
  disabled?: boolean;
}) {
  return (
    <label class="d-row">
      <span>{label}</span>
      <select
        class="g-select"
        aria-label={label}
        data-doc-input
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(e.currentTarget.value)}
      >
        <option value="">{empty}</option>
        {value && !options.some((o) => o.value === value) && <option value={value}>{value}</option>}
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </label>
  );
}

export function ColorField({
  label,
  value,
  onChange,
  theme = {},
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  /** Colors of the site theme by name, for the swatch. */
  theme?: Record<string, string>;
}) {
  const named = themeColor(value);
  const text = named?.label ?? value;
  const names = useId();
  const [draft, setDraft] = useState(text);
  useEffect(() => setDraft(text), [text]);
  return (
    <label class="d-row">
      <span>{label}</span>
      <span class="d-color">
        <input
          type="color"
          aria-label={label + t('panels.design.fields.swatch')}
          value={toColorInput(named ? (theme[named.name] ?? '') : value)}
          onInput={(e) => onChange(e.currentTarget.value)}
        />
        <input
          data-doc-input
          aria-label={label}
          value={draft}
          maxLength={32}
          spellcheck={false}
          list={names}
          onInput={(e) => {
            const v = e.currentTarget.value;
            setDraft(v);
            if (!v.trim() || parseColor(v)) onChange(parseColor(v) ?? '');
          }}
        />
        <datalist id={names}>
          {THEME_COLORS.map((c) => (
            <option key={c.name} value={c.label} />
          ))}
        </datalist>
      </span>
    </label>
  );
}

export function LengthField({
  label,
  value,
  onChange,
  units = UNITS,
  fallback = 'px',
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  units?: readonly Unit[];
  fallback?: Unit;
}) {
  const unit = unitOf(value, fallback);
  const n = unit === 'auto' ? '' : numOf(value);
  const start = useRef({ x: 0, n: 0, unit: fallback });
  // What is being typed, so that `-0.` is not rewritten to `0` on the way to `-0.04`.
  const [draft, setDraft] = useState<string | null>(null);
  const typed = useRef(false);
  useLayoutEffect(() => {
    // Undo, a reset or another person's edit replaces the draft. The change it made itself does not.
    if (!typed.current) setDraft(null);
    typed.current = false;
  }, [value]);

  const applyNum = (raw: string, u: Unit) => onChange(withUnit(raw, u, value));

  const onScrubMove = (e: PointerEvent) => {
    const u = start.current.unit;
    if (u === 'auto') return;
    const delta = Math.round(e.clientX - start.current.x);
    onChange(withUnit(String(start.current.n + delta * stepFor(u, false)), u, value));
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault();
    setDraft(null);
    const dir = e.key === 'ArrowUp' ? 1 : -1;
    onChange(bumpLength(value, dir * stepFor(unit, e.shiftKey), fallback));
  };

  return (
    <label class="d-row">
      <span
        class="d-scrub"
        onPointerDown={(e) => {
          if (unit === 'auto') return;
          const len = parseLength(value);
          start.current = { x: e.clientX, n: len?.n ?? 0, unit };
          e.currentTarget.setPointerCapture(e.pointerId);
        }}
        onPointerMove={(e) => {
          if (e.currentTarget.hasPointerCapture(e.pointerId)) onScrubMove(e);
        }}
      >
        {label}
      </span>
      <span class="d-len">
        <input
          data-doc-input
          aria-label={label}
          inputMode="decimal"
          value={draft ?? n}
          placeholder={n || unit === 'auto' ? undefined : value}
          title={value}
          disabled={unit === 'auto'}
          onInput={(e) => {
            const raw = e.currentTarget.value;
            typed.current = withUnit(raw, unit, value) !== value;
            setDraft(raw);
            applyNum(raw, unit);
          }}
          onBlur={() => setDraft(null)}
          onKeyDown={onKey}
        />
        <select
          aria-label={label + t('panels.design.fields.unit')}
          data-doc-input
          value={unit}
          onChange={(e) => {
            const u = e.currentTarget.value;
            const next = units.find((x) => x === u);
            if (next !== undefined) applyNum(n, next);
          }}
        >
          {units.map((u) => (
            <option key={u} value={u}>
              {u || '×'}
            </option>
          ))}
        </select>
      </span>
    </label>
  );
}

export function SpacingField({
  label,
  sides,
  linked,
  onLinked,
  onSide,
  onAll,
}: {
  label: string;
  sides: Sides;
  linked: boolean;
  onLinked: (v: boolean) => void;
  onSide: (side: Side, v: string) => void;
  onAll: (v: string) => void;
}) {
  const names: Record<Side, string> = { top: 'T', right: 'R', bottom: 'B', left: 'L' };
  return (
    <div class="d-space">
      <div class="d-space-head">
        <span>{linked ? '' : label}</span>
        <button
          type="button"
          class={linked ? 'd-link is-on' : 'd-link'}
          aria-pressed={linked}
          aria-label={linked ? t('panels.design.fields.unlink') + label : t('panels.design.fields.link') + label}
          onClick={() => onLinked(!linked)}
        >
          {linked ? t('panels.design.fields.edit_sides') : t('panels.design.fields.link_sides')}
        </button>
      </div>
      {linked ? (
        <LengthField label={label} value={sides.top} onChange={onAll} />
      ) : (
        <div class="d-sides">
          {SIDES.map((side) => (
            <LengthField
              key={side}
              label={label + ' ' + names[side]}
              value={sides[side]}
              onChange={(v) => onSide(side, v)}
            />
          ))}
        </div>
      )}
    </div>
  );
}
