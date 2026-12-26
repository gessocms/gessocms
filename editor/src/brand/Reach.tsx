import { useState } from 'preact/hooks';
import { isSaid, Where } from '../locations/Where';
import { EVERYWHERE, isAll, type Audience, type Group } from './api';
import { groupsOf, rowsOf, whereOf } from './names';

/** The question of every change of head office, which locations, about websites. */
export function Reach({ value, change, locations, groups, label, disabled }: {
  value: Audience;
  /** `said` is false while somebody chose "All except …" or "Only …" and named nobody yet. */
  change: (next: Audience, said: boolean) => void;
  locations: { id: string; name: string; groups: string[] }[]; groups: Group[]; label: string; disabled?: boolean;
}) {
  // "All except nobody" is the same as everywhere, but not while somebody is about to say who.
  const [where, set] = useState(() => whereOf(value));
  return <fieldset class="reach" disabled={disabled}>
    <Where nobody label={label} value={where} groups={groupsOf(groups, locations)} rows={rowsOf(locations, groups, value.but)} onChange={(next) => {
      set(next);
      const all = next.how === 'all' || (next.how === 'except' && !isSaid(next));
      const one: Audience = all ? EVERYWHERE : { ...value, only: next.how === 'only', groups: next.groups, locations: next.places };
      change(isAll(one) ? EVERYWHERE : one, isSaid(next, true));
    }} />
  </fieldset>;
}
