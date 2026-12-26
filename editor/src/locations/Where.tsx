import { useState } from 'preact/hooks';
import { Input } from '../ui/controls';
import { t } from '../words';
import { byName } from './say';
import { has, type Group, type Row, type Where as At } from './model';

const LISTED = 50;

/** Pick locations by name. Those that are picked come first. */
export function Places({ rows, value, onChange, label }: { rows: Row[]; value: string[]; onChange: (ids: string[]) => void; label: string }) {
  const [query, search] = useState('');
  const [first] = useState(value);
  const words = query.trim().toLowerCase();
  const found = byName(rows).filter(({ name, address }) => !words || `${name} ${address}`.toLowerCase().includes(words));
  const sorted = words ? found : [...found].sort((a, b) => Number(first.includes(b.id)) - Number(first.includes(a.id)));
  return (
    <fieldset class="loc-pick">
      <legend>{label}</legend>
      {rows.length > 8 && <Input type="search" aria-label={t('locations.Where.find')} placeholder={t('locations.Where.find')} value={query} onInput={(event) => search(event.currentTarget.value)} />}
      <ul>
        {sorted.slice(0, LISTED).map((row) => (
          <li key={row.id}>
            <label class="check">
              <input type="checkbox" checked={value.includes(row.id)}
                onChange={(event) => onChange(event.currentTarget.checked ? [...value, row.id] : value.filter((id) => id !== row.id))} />
              <span>{row.name} <small>{row.town}</small></span>
            </label>
          </li>
        ))}
      </ul>
      {sorted.length > LISTED && <small>{t('locations.Where.more', { count: sorted.length - LISTED })}</small>}
      {!sorted.length && <small>{t('locations.Where.none')}</small>}
    </fieldset>
  );
}

/** The one question of every change of head office: which locations? */
export function Where({ value, onChange, groups, rows, label, nobody }: {
  value: At;
  onChange: (value: At) => void;
  groups: Group[];
  rows: Row[];
  label: string;
  /** Nobody is an answer too: it is prepared, and no location has it yet. */
  nobody?: boolean;
}) {
  const how = (next: At['how']) => onChange(next === 'all' ? { how: 'all' } : { ...value, how: next });
  const count = rows.filter((row) => has(value, row)).length;
  const choices = { all: t('locations.model.all'), except: t('locations.Where.except'), only: t('locations.Where.only') };
  const picked = value.groups ?? [];
  const empty = value.how !== 'all' && !picked.length && !value.places?.length;
  return (
    <fieldset class="loc-where">
      <legend>{label}</legend>
      <div class="view-toggle" role="group" aria-label={label}>
        {(['all', 'except', 'only'] as const).map((key) => (
          <button type="button" key={key} aria-pressed={value.how === key} onClick={() => how(key)}>{choices[key]}</button>
        ))}
      </div>
      {value.how !== 'all' && (
        <div class="loc-named">
          {groups.length > 0 && (
            <fieldset class="loc-pick">
              <legend>{t('locations.Where.groups')}</legend>
              <ul class="loc-groups">
                {groups.map((group) => (
                  <li key={group.id}>
                    <label class="check">
                      <input type="checkbox" checked={picked.includes(group.id)} onChange={(event) => onChange({
                        ...value, groups: event.currentTarget.checked ? [...picked, group.id] : picked.filter((id) => id !== group.id),
                      })} />
                      <span>{group.name} <small>{group.count}</small></span>
                    </label>
                  </li>
                ))}
              </ul>
            </fieldset>
          )}
          <Places rows={rows} value={value.places ?? []} onChange={(places) => onChange({ ...value, places })} label={t('locations.Where.places')} />
        </div>
      )}
      <p class="loc-count" role="status">
        {empty && !(nobody && value.how === 'only') ? t('locations.Where.choose') : t('locations.Where.count', { count, all: rows.length })}
      </p>
    </fieldset>
  );
}

/** Whether somebody said enough to go on. */
export const isSaid = (value: At, nobody = false) =>
  value.how === 'all' || !!value.groups?.length || !!value.places?.length || (nobody && value.how === 'only');
