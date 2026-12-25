import type { Setting } from './addons';

/** One thing to choose about a block or a program of an add-on. */
export function SettingField({ setting, value = setting.start, onChange, disabled, class: named }: {
  setting: Setting; value?: Setting['start']; onChange: (value: Setting['start']) => void; disabled?: boolean; class?: string;
}) {
  const { name, type, choices = [], min, max } = setting;
  if (type === 'flag') return (
    <label class="own-check">
      <input type="checkbox" checked={value === true} disabled={disabled} onChange={(e) => onChange(e.currentTarget.checked)} />
      {name}
    </label>
  );
  return (
    <label class={named}>
      <span>{name}</span>
      {type === 'choice'
        ? <select class="g-select" value={String(value)} disabled={disabled} onChange={(e) => onChange(e.currentTarget.value)}>{choices.map((one) => <option key={one.id} value={one.id}>{one.name}</option>)}</select>
        : type === 'number'
          ? <input class="g-input" type="number" step="any" min={min} max={max} value={Number(value)} disabled={disabled} onChange={({ currentTarget: at }) => (at.value && at.validity.valid ? onChange(at.valueAsNumber) : (at.value = String(value)))} />
          : <input class="g-input" value={String(value)} maxLength={2000} disabled={disabled} onInput={(e) => onChange(e.currentTarget.value)} />}
    </label>
  );
}
