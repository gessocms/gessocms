import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Dialog, Input, Select, Table } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { useUnsaved } from '../ui/unsaved';
import { t } from '../words';
import { byName } from '../locations/say';
import { type Audience, type Brand, type Table as Answer } from './api';
import { ruleOf } from './names';
import { Reach } from './Reach';

const ROWS = 60;
const COLUMNS = 12;

/** Which entries are at which locations: the whole table, one location, or one entry with its rule. */
export function Services({ api }: { api: Brand }) {
  const { value, error, reload } = useLoaded((signal) => api.get<Answer>('/services', signal), [api.base]);
  const [type, setType] = useState('');
  const [where, setWhere] = useState('');
  const [what, setWhat] = useState('');
  const [rows, setRows] = useState(ROWS);
  const [from, setFrom] = useState(0);
  /** Boxes that were ticked or cleared, by entry and location, until somebody saves. */
  const [turned, turn] = useState<Record<string, boolean>>({});
  const [rule, setRule] = useState<{ id: string; title: string; audience: Audience; unsaid?: boolean }>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const count = Object.keys(turned).length;
  useUnsaved(count > 0);
  if (error && !value) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton rows label={t('brand.Services.loading_services')} />;
  const current = value.types.find(({ id }) => id === type) ?? value.types[0];
  if (!current) return <Empty title={t('brand.Services.no_services_yet')}>{t('brand.Services.share_a_content_type_under')}</Empty>;
  const empty = value.types.find(({ entries }) => !entries.length) && !value.types.some(({ entries }) => entries.length);
  if (empty) return <Empty title={t('brand.Services.no_entries', { name: current.name })} action={<a class="g-button" href={'?collection=' + encodeURIComponent(current.id)}>{t('locations.Changes.open')}</a>}>{t('brand.Services.no_entries_help')}</Empty>;
  const has = (words: string, name: string) => name.toLowerCase().includes(words.trim().toLowerCase());
  const locations = byName(value.locations.map((one, at) => ({ ...one, at })).filter((one) => one.state !== 'left' && has(where, one.name)));
  const all = current.entries.filter((one) => has(what, one.title));
  const entries = all.slice(from, from + COLUMNS);
  const key = (entry: string, location: string) => entry + ' ' + location;
  const isOn = (entry: (typeof entries)[number], location: (typeof locations)[number]) => turned[key(entry.id, location.id)] ?? entry.on[location.at] === '1';
  const flip = (pairs: [(typeof entries)[number], (typeof locations)[number]][], on: boolean) => {
    const next = { ...turned };
    for (const [entry, location] of pairs) {
      const was = entry.on[location.at] === '1';
      if (was === on) delete next[key(entry.id, location.id)];
      else next[key(entry.id, location.id)] = on;
    }
    turn(next);
  };
  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setProblem('');
    try {
      await work();
      reload();
    } catch (cause) {
      setProblem(messageOf(cause));
    } finally {
      setBusy(false);
    }
  };
  const save = () => run(async () => {
    // Entries that change at the same locations go in one step.
    const steps = new Map<string, { entries: string[]; locations: string[]; on: boolean }>();
    for (const on of [true, false])
      for (const { id } of current.entries) {
        const at = value.locations.filter((one) => turned[key(id, one.id)] === on).map((one) => one.id);
        if (!at.length) continue;
        const same = `${on} ${at.join(' ')}`;
        const step = steps.get(same) ?? { entries: [], locations: at, on };
        step.entries.push(id);
        steps.set(same, step);
      }
    for (const step of steps.values()) await api.put('/services', step);
    turn({});
  });
  return <div class="brand-part">
    {problem && <Problem>{problem}</Problem>}
    {rule && <Dialog title={rule.title} class="brand-form" onDismiss={() => setRule(undefined)}>
      <Reach value={rule.audience} label={t('locations.Services.who')} change={(audience, said) => setRule({ ...rule, audience, unsaid: !said })} locations={value.locations.filter((one) => one.state !== 'left')} groups={value.groups} />
      <div class="confirm-actions">
        <Button onClick={() => setRule(undefined)}>{t('brand.Services.cancel')}</Button>
        <Button variant="primary" disabled={rule.unsaid} onClick={() => { setRule(undefined); void run(() => api.put('/services', { entries: [rule.id], audience: rule.audience })); }}>{t('brand.Services.save_and_publish')}</Button>
      </div>
    </Dialog>}
    <div class="brand-tools">
      {value.types.length > 1 && <Select aria-label={t('brand.Services.content_type')} value={current.id} disabled={count > 0} onChange={(e) => { setType(e.currentTarget.value); setFrom(0); }}>
        {value.types.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
      </Select>}
      <Input type="search" aria-label={t('locations.Where.find')} placeholder={t('locations.Where.find')} value={where} onInput={(e) => setWhere(e.currentTarget.value)} />
      <Input type="search" aria-label={t('brand.Services.search_in', { name: current.name })} placeholder={t('brand.Services.search_in', { name: current.name })} value={what} onInput={(e) => { setWhat(e.currentTarget.value); setFrom(0); }} />
    </div>
    {all.length > COLUMNS && <div class="brand-pages">
      <Button disabled={!from} onClick={() => setFrom(from - COLUMNS)}>{t('brand.Services.back')}</Button>
      <span>{from + 1}–{Math.min(from + COLUMNS, all.length)} / {all.length}</span>
      <Button disabled={from + COLUMNS >= all.length} onClick={() => setFrom(from + COLUMNS)}>{t('brand.Services.next')}</Button>
    </div>}
    {!value.locations.length && <p>{t('brand.Services.add_a_location_first')}</p>}
    {!!value.locations.length && <Table caption={t('brand.Services.by_location', { name: current.name })} class="brand-matrix">
      <thead>
        <tr><th scope="col">{t('locations.HeadOffice.location')}</th>{entries.map((entry) => <th scope="col" key={entry.id}>
          <span>{entry.title}</span>
          <Button variant="ghost" aria-label={t('brand.Services.change_where_it_is', { title: entry.title, audience: ruleOf(entry.audience, value.locations, value.groups) })} disabled={busy || count > 0} onClick={() => setRule(entry)}>{ruleOf(entry.audience, value.locations, value.groups)}</Button>
        </th>)}</tr>
        {locations.length > 1 && <tr class="brand-each"><th scope="row">{t('brand.Services.these', { count: locations.length })}</th>{entries.map((entry) => {
          const on = locations.filter((one) => isOn(entry, one)).length;
          return <td key={entry.id}><input type="checkbox" aria-label={t('brand.Services.at_all_of_these', { title: entry.title })} checked={on === locations.length} disabled={busy}
            ref={(box) => { if (box) box.indeterminate = on > 0 && on < locations.length; }}
            onChange={(e) => flip(locations.map((one) => [entry, one]), e.currentTarget.checked)} /></td>;
        })}</tr>}
      </thead>
      <tbody>{locations.slice(0, rows).map((one) => <tr key={one.id}>
        <th scope="row">{one.name}</th>
        {entries.map((entry) => <td key={entry.id} data-turned={key(entry.id, one.id) in turned || undefined}>
          <input type="checkbox" aria-label={`${entry.title}, ${one.name}`} checked={isOn(entry, one)} disabled={busy} onChange={(e) => flip([[entry, one]], e.currentTarget.checked)} />
        </td>)}
      </tr>)}</tbody>
    </Table>}
    {locations.length > rows && <Button onClick={() => setRows(rows + ROWS)}>{t('brand.Services.show_more')}</Button>}
    {count > 0 && <div class="brand-save" role="status">
      <span>{t('brand.Services.turned', { count })}</span>
      <Button disabled={busy} onClick={() => turn({})}>{t('brand.Services.undo')}</Button>
      <Button variant="primary" disabled={busy} onClick={() => void save()}>{t('brand.Services.save_and_publish')}</Button>
    </div>}
  </div>;
}
