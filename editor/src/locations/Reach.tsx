import { useId, useState } from 'preact/hooks';
import { Input } from '../ui/controls';
import { EVERYWHERE, isAll, type Audience, type Group } from './api';
import { t } from '../words';

type One = { id: string; name: string };

/** At how many names a list gets a search. */
const MANY = 12;

/** Where something is: at all locations, at all except some, or only at some. */
export function Reach({ value, change, locations, groups, disabled }: {
  value: Audience; change: (next: Audience) => void; locations: One[]; groups: Group[]; disabled?: boolean;
}) {
  const name = useId();
  const [mode, setMode] = useState<'all' | 'except' | 'only'>(value.only ? 'only' : isAll(value) ? 'all' : 'except');
  const [text, setText] = useState('');
  const pick = (next: typeof mode) => {
    setMode(next);
    change(next === 'all' ? EVERYWHERE : { ...value, only: next === 'only' });
  };
  const toggle = (what: 'groups' | 'locations', id: string, on: boolean) => {
    const now = (value[what] ?? []).filter((one) => one !== id);
    change({ ...value, [what]: on ? [...now, id] : now });
  };
  const radio = (id: typeof mode, label: string) => <label class="check">
    <input type="radio" name={name} checked={mode === id} disabled={disabled} onChange={() => pick(id)} /> {label}
  </label>;
  const list = (what: 'groups' | 'locations', all: One[]) => all.map((one) => <label class="check" key={one.id}>
    <input type="checkbox" checked={!!value[what]?.includes(one.id)} disabled={disabled} onChange={(e) => toggle(what, one.id, e.currentTarget.checked)} /> {one.name}
  </label>);
  const words = text.trim().toLowerCase();
  const found = locations.filter((one) => !words || one.name.toLowerCase().includes(words) || value.locations?.includes(one.id));
  return <fieldset class="reach">
    <legend>{t('locations.Reach.where')}</legend>
    <div class="reach-modes">
      {radio('all', t('locations.Reach.all_locations'))}
      {radio('except', t('locations.Reach.all_except'))}
      {radio('only', t('locations.Reach.only'))}
    </div>
    {mode !== 'all' && <div class="reach-names">
      {!!groups.length && <fieldset><legend>{t('locations.Reach.groups')}</legend>{list('groups', groups)}</fieldset>}
      <fieldset>
        <legend>{t('locations.Reach.locations')}</legend>
        {locations.length > MANY && <Input type="search" value={text} aria-label={t('locations.Reach.search_locations')} placeholder={t('locations.Reach.search_locations')} onInput={(e) => setText(e.currentTarget.value)} />}
        <div class="reach-list">{list('locations', found)}</div>
      </fieldset>
    </div>}
    {mode === 'except' && <small>{t('locations.Reach.locations_that_join_later_have')}</small>}
  </fieldset>;
}
