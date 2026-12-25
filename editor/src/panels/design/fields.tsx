import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';
import {
  SIDES,
  UNITS,
  bumpLength,
  chosen,
  numOf,
  parseColor,
  parseLength,
  stepFor,
  serializeShorthand,
  toColorInput,
  unitOf,
  withUnit,
  type Choice,
  type Side,
  type Sides,
  type Unit,
} from './style';
import { anchorOf, type Anchor } from './anchor';
import { sum } from './sum';
import './names.css';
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

type Menu = typeof import('./NamesMenu').NamesMenu;

function loadMenu(): Promise<{ NamesMenu: Menu }> {
  const url = './namesMenu.js';
  return import.meta.env.DEV ? import('./NamesMenu') : import(/* @vite-ignore */ url);
}

/** The names of the site for a field, and a way to choose one of them. */
function NamesButton({ label, names, value, onChange }: {
  label: string;
  names: readonly Choice[];
  value: string;
  onChange: (css: string) => void;
}) {
  const [anchor, open] = useState<Anchor>();
  const [Menu, setMenu] = useState<Menu | null>(null);
  if (!names.length) return null;
  return (
    <>
      <button type="button" class="d-names" aria-haspopup="dialog" aria-label={t('panels.design.fields.choose_a_name_for', { label })} title={t('panels.design.fields.names_of_this_site')}
        onClick={(e) => {
          open(anchorOf(e.currentTarget));
          void loadMenu().then((m) => setMenu(() => m.NamesMenu), () => {});
        }}>
        <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true"><path d="m4 6 4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
      </button>
      {Menu && anchor && <Menu label={label} names={names} value={value} anchor={anchor} choose={onChange} close={() => open(undefined)} />}
    </>
  );
}

/** What a value stands for: the one behind a name, or itself. */
const meaning = (value: string, names: readonly Choice[]) => chosen(value, names)?.value ?? value;

/** A size of the site whose name is not known, or not yet, is said in words instead of code. */
const spoken = (value: string) => (value.includes('var(') ? t('panels.design.fields.of_the_site') : value);

export function ColorField({
  label,
  value,
  onChange,
  names = [],
  from = '',
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  /** Colours of the site. */
  names?: readonly Choice[];
  /** What holds while there is no value here. */
  from?: string;
}) {
  const text = chosen(value, names)?.name ?? value;
  const list = useId();
  const [draft, setDraft] = useState(text);
  useEffect(() => setDraft(text), [text]);
  return (
    <div class="d-row">
      <span>{label}</span>
      <span class="d-color">
        <input
          type="color"
          aria-label={t('panels.design.fields.swatch', { label })}
          data-none={(!value && !from) || undefined}
          value={toColorInput(meaning(value || from, names))}
          onInput={(e) => onChange(e.currentTarget.value)}
        />
        <input
          data-doc-input
          aria-label={label}
          value={draft}
          placeholder={chosen(from, names)?.name ?? from}
          maxLength={64}
          spellcheck={false}
          list={list}
          onInput={(e) => {
            const v = e.currentTarget.value;
            setDraft(v);
            const parsed = parseColor(v, names);
            if (!v.trim() || parsed) onChange(parsed ?? '');
          }}
        />
        <datalist id={list}>
          {names.map((c) => (
            <option key={c.css} value={c.name} />
          ))}
        </datalist>
        <NamesButton label={label} names={names} value={value} onChange={onChange} />
      </span>
    </div>
  );
}

export function LengthField({
  label,
  value,
  onChange,
  units = UNITS,
  fallback = 'px',
  names = [],
  from = '',
}: {
  label: string;
  value: string;
  onChange: (v: string) => void;
  /** Sizes of the site. */
  names?: readonly Choice[];
  /** What holds while there is no value here. */
  from?: string;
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

  const named = names.find((c) => c.css === value);
  if (named)
    return (
      <div class="d-row">
        <span>{label}</span>
        <span class="d-len">
          <span class="d-named">{named.name} <small>{named.value}</small></span>
          <button type="button" class="d-names" aria-label={t('panels.design.fields.use_an_own_value_for', { label })}
            onClick={() => onChange(named.value)}>×</button>
          <NamesButton label={label} names={names} value={value} onChange={onChange} />
        </span>
      </div>
    );

  const applyNum = (raw: string, u: Unit) => onChange(withUnit(raw, u, value));

  const onScrubMove = (e: PointerEvent) => {
    const u = start.current.unit;
    if (u === 'auto') return;
    const delta = Math.round(e.clientX - start.current.x);
    onChange(withUnit(String(start.current.n + delta * stepFor(u, false)), u, value));
  };

  /** A sum, or a size with a unit of its own, once it is finished. */
  const settle = () => {
    const next = draft !== null && !typed.current && sum(draft, unit, value);
    if (next && next !== value && units.includes(unitOf(next, fallback))) onChange(next);
    setDraft(null);
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Enter') return settle();
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault();
    setDraft(null);
    const dir = e.key === 'ArrowUp' ? 1 : -1;
    onChange(bumpLength(value, dir * stepFor(unit, e.shiftKey), fallback));
  };

  return (
    <div class="d-row">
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
          placeholder={n || unit === 'auto' ? undefined : spoken(value || meaning(from, names))}
          title={spoken(value)}
          disabled={unit === 'auto'}
          onInput={(e) => {
            const raw = e.currentTarget.value;
            typed.current = withUnit(raw, unit, value) !== value;
            setDraft(raw);
            applyNum(raw, unit);
          }}
          onBlur={settle}
          onKeyDown={onKey}
        />
        <select
          aria-label={t('panels.design.fields.unit', { label })}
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
        <NamesButton label={label} names={names} value={value} onChange={onChange} />
      </span>
    </div>
  );
}

export function SpacingField({
  label,
  sides,
  linked,
  onLinked,
  onSide,
  onAll,
  names,
  from,
}: {
  label: string;
  sides: Sides;
  linked: boolean;
  onLinked: (v: boolean) => void;
  onSide: (side: Side, v: string) => void;
  onAll: (v: string) => void;
  names?: readonly Choice[];
  from?: Sides;
}) {
  const short: Record<Side, string> = { top: 'T', right: 'R', bottom: 'B', left: 'L' };
  return (
    <div class="d-space">
      <div class="d-space-head">
        <span>{linked ? '' : label}</span>
        <button
          type="button"
          class={linked ? 'd-link is-on' : 'd-link'}
          aria-pressed={linked}
          aria-label={linked ? t('panels.design.fields.unlink', { label }) : t('panels.design.fields.link', { label })}
          onClick={() => onLinked(!linked)}
        >
          {linked ? t('panels.design.fields.edit_sides') : t('panels.design.fields.link_sides')}
        </button>
      </div>
      {linked ? (
        <LengthField label={label} names={names} from={from && serializeShorthand(from)} value={sides.top} onChange={onAll} />
      ) : (
        <div class="d-sides">
          {SIDES.map((side) => (
            <LengthField
              key={side}
              label={label + ' ' + short[side]}
              value={sides[side]}
              names={names}
              from={from?.[side]}
              onChange={(v) => onSide(side, v)}
            />
          ))}
        </div>
      )}
    </div>
  );
}

export function OpacityField({ value, from, onChange }: { value: string; from?: string; onChange: (v: string) => void }) {
  return (
    <label class="d-row">
      <span>{t('panels.design.DesignPanel.opacity')}</span>
      <input
        data-doc-input
        aria-label={t('panels.design.DesignPanel.opacity')}
        inputMode="decimal"
        value={value}
        placeholder={from}
        maxLength={8}
        onInput={(e) => onChange(e.currentTarget.value)}
      />
    </label>
  );
}
