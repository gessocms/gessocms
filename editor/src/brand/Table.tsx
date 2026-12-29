import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Icon, MORE } from '../collections/Icon';
import { Copyable } from '../connect/Copyable';
import { loadZone, siteZone } from '../publish/siteZone';
import { Button, Dialog, Input, Select, Table } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Menu } from '../ui/Menu';
import { readable } from '../ui/time';
import { differs, SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { t } from '../words';
import { TONES, type Brand, type Group, type Location } from './api';
import { locationsIn, readTable, tableOf, type Row } from './csv';
import { zoneName, zones } from '../collections/zoneList';
import { zoneText } from '../collections/zones';
import { Columns, type Column } from '../locations/Columns';
import { byName } from '../locations/say';
import { inBraces, standingOf } from './names';

interface Answer { locations: Location[]; groups: Group[]; keys: string[] }
interface Invitation { id?: string; name: string; invitation: string }

/** Rows that are drawn at once. */
const ROWS = 100;

export function LocationTable({ api }: { api: Brand }) {
  const { value, error, reload } = useLoaded((signal) => api.get<Answer>('/locations', signal), [api.base]);
  const [text, setText] = useState('');
  const [only, setOnly] = useState('');
  const [rows, setRows] = useState(ROWS);
  const [edited, edit] = useState<Location | 'new'>();
  const [gone, setGone] = useState<Location>();
  const [invited, setInvited] = useState<Invitation[]>([]);
  const [table, setTable] = useState<{ rows: Row[]; strange: string[]; read: Column[] }>();
  const [problem, setProblem] = useState('');
  useUnsaved(!!invited.length, SHOWN_ONCE);
  useEffect(() => void loadZone(), []);
  if (error && !value) return <LoadError retry={reload}>{error}</LoadError>;
  if (!value) return <Skeleton rows label={t('brand.Table.loading_locations')} />;
  const { locations, groups } = value;
  // `{name}` is there without anybody filling it in.
  const keys = value.keys.filter((key) => key !== 'name');
  // A value that no location has is one that nobody needs.
  const used = keys.filter((key) => locations.some((one) => one.values[key]));
  const without = (one: Location) => used.filter((key) => !one.values[key]);
  const run = async (work: () => Promise<unknown>) => {
    setProblem('');
    try {
      await work();
      reload();
    } catch (cause) {
      setProblem(messageOf(cause));
    }
  };
  async function choose(file?: File) {
    if (!file) return;
    const found = locationsIn(readTable(await file.text()), keys);
    setProblem(found?.rows.length ? '' : t('brand.Table.this_table_has_no_column'));
    if (found?.rows.length) setTable(found);
  }
  function save() {
    const url = URL.createObjectURL(new Blob([tableOf(locations, keys)], { type: 'text/csv' }));
    const link = Object.assign(document.createElement('a'), { href: url, download: 'locations.csv' });
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  const words = text.trim().toLowerCase();
  const matches = byName(locations).filter((one) => (!words || [one.name, ...one.groups, ...Object.values(one.values)].some((said) => said.toLowerCase().includes(words)))
    && (!only || (only === '!' ? ['silent', 'trouble', 'waits', 'behind'].includes(one.standing) || !!without(one).length : one.groups.includes(only))));
  const add = <Button onClick={() => edit('new')}>{t('locations.HeadOffice.new')}</Button>;
  const file = <label class="g-button g-button--secondary brand-file">{t('locations.HeadOffice.table_in')}
    <input class="sr-only" type="file" accept=".csv,.tsv,text/csv" onChange={(e) => { void choose(e.currentTarget.files?.[0]); e.currentTarget.value = ''; }} />
  </label>;
  return <div class="brand-part">
    {problem && <Problem>{problem}</Problem>}
    {!!invited.length && <Invitations all={invited} close={() => setInvited([])} />}
    {edited && <LocationForm api={api} location={edited === 'new' ? undefined : edited} keys={keys} groups={groups} close={() => edit(undefined)}
      saved={(made) => { edit(undefined); setInvited(made); reload(); }} />}
    {table && <Dialog title={t('locations.HeadOffice.table_in')} onDismiss={() => setTable(undefined)}>
      <p>{t('brand.Table.rows_known', { count: table.rows.length, known: table.rows.filter((row) => locations.some((one) => one.name.toLowerCase() === row.name.toLowerCase())).length })}</p>
      <Columns list={table.read} />
      {!!table.strange.length && <p>{t('brand.Table.columns_without_a_value_of', { strange: table.strange.join(', ') })}</p>}
      <div class="confirm-actions">
        <Button onClick={() => setTable(undefined)}>{t('brand.Table.cancel')}</Button>
        <Button variant="primary" onClick={() => void run(async () => {
          setTable(undefined);
          const { invitations } = await api.put<{ invitations: Invitation[] }>('/locations', { locations: table.rows });
          setInvited(invitations);
        })}>{t('brand.Table.save_all')}</Button>
      </div>
    </Dialog>}
    {gone && <Dialog title={t('brand.Table.remove', { name: gone.name })} onDismiss={() => setGone(undefined)}>
      <p>{t('brand.Table.its_website_keeps_running_with')}</p>
      <div class="confirm-actions">
        <Button onClick={() => setGone(undefined)}>{t('brand.Table.cancel')}</Button>
        <Button variant="danger" onClick={() => { setGone(undefined); void run(() => api.drop(`/locations/${gone.id}`)); }}>{t('brand.Table.remove_2')}</Button>
      </div>
    </Dialog>}
    {!locations.length && <Empty title={t('brand.Table.no_locations_yet')} action={<div class="settings-actions">{add}{file}</div>}>{t('brand.Table.add_the_first_one_or')}</Empty>}
    {!!locations.length && <>
      <div class="brand-tools">
        <Input type="search" aria-label={t('locations.Where.find')} placeholder={t('locations.Where.find')} value={text} onInput={(e) => setText(e.currentTarget.value)} />
        <select class="g-select" aria-label={t('brand.Table.show')} value={only} onChange={(e) => setOnly(e.currentTarget.value)}>
          <option value="">{t('locations.model.all')}</option>
          <option value="!">{t('brand.Table.those_that_need_a_look')}</option>
          {groups.map(({ id, name }) => <option key={id} value={name}>{name}</option>)}
        </select>
        {add}
        {file}
        <Button onClick={save}>{t('locations.HeadOffice.table_out')}</Button>
      </div>
      <p role="status" class="brand-count">{t('brand.Table.count', { count: matches.length })}</p>
      <Table caption={t('pages.menu.locations')} class="brand-table">
        <thead><tr><th scope="col">{t('locations.HeadOffice.location')}</th><th scope="col">{t('brand.Table.where_it_stands')}</th><th scope="col">{t('brand.Table.website')}</th><th scope="col">{t('brand.Table.version')}</th><th scope="col">{t('brand.Table.last_contact')}</th><th scope="col"><span class="sr-only">{t('brand.Table.actions')}</span></th></tr></thead>
        <tbody>{matches.slice(0, rows).map((one) => <tr key={one.id}>
          <th scope="row">{one.name}{!!one.groups.length && <small>{one.groups.join(', ')}</small>}</th>
          <td data-label={t('brand.Table.where_it_stands')}>
            <Badge tone={one.state === 'joined' ? TONES[one.standing] : 'plain'}>{one.state === 'joined' ? standingOf(one.standing) : one.state === 'left' ? t('brand.Table.left') : t('brand.Table.invited')}</Badge>
            {one.trouble && <small>{one.trouble}</small>}
            {!!without(one).length && <small>{t('brand.Table.without', { keys: inBraces(without(one)) })}</small>}
            {!!one.own && <small>{t('locations.HeadOffice.versions', { count: one.own })}</small>}
          </td>
          <td data-label={t('brand.Table.website')}>{one.address ? <a href={one.address} target="_blank" rel="noopener noreferrer">{one.address.replace(/^https?:\/\//, '')}</a> : '—'}</td>
          <td data-label={t('brand.Table.version')}>{one.version ?? '—'}</td>
          <td data-label={t('brand.Table.last_contact')}>{one.contactAt ? <time dateTime={new Date(one.contactAt).toISOString()}>{readable(one.contactAt)}</time> : '—'}</td>
          <td class="brand-more">
            <Button aria-label={t('brand.Table.edit', { name: one.name })} onClick={() => edit(one)}>{t('brand.Table.edit_2')}</Button>
            <Menu variant="ghost" class="g-close" aria-label={t('brand.Table.more_for', { name: one.name })} label={<Icon path={MORE} size={18} />}>
              <button type="button" onClick={() => void run(async () => {
                const { invitation } = await api.post<{ invitation: string }>(`/locations/${one.id}/invite`);
                setInvited([{ name: one.name, invitation }]);
              })}>{t('brand.Table.new_invitation')}</button>
              <hr />
              <button type="button" class="danger" onClick={() => setGone(one)}>{t('brand.Table.remove_2')}</button>
            </Menu>
          </td>
        </tr>)}</tbody>
      </Table>
      {matches.length > rows && <Button onClick={() => setRows(rows + ROWS)}>{t('brand.Table.show_more')}</Button>}
      {!matches.length && <p>{t('locations.Where.none')}</p>}
    </>}
  </div>;
}

/** Shown once: head office keeps only a print of the code in them. */
function Invitations({ all, close }: { all: Invitation[]; close: () => void }) {
  const file = () => {
    const url = URL.createObjectURL(new Blob([all.map(({ name, invitation }) => `${name}\r\n${invitation}\r\n\r\n`).join('')], { type: 'text/plain' }));
    Object.assign(document.createElement('a'), { href: url, download: 'invitations.txt' }).click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  };
  return <aside class="settings-secret brand-invited">
    <h2>{t('brand.Table.invitations', { count: all.length })}</h2>
    <p>{t('brand.Table.copy_it_now_it_is')}</p>
    {all.length > 3 ? <Button onClick={file}>{t('brand.Table.save_all_as_a_file')}</Button> : all.map((one) => <Copyable key={one.invitation} label={one.name} value={one.invitation} />)}
    <p>{t('brand.Table.in_a_website_that_is', { code: <code>{t('brand.Table.gesso_join')}</code> })}</p>
    <div class="settings-actions"><Button onClick={close}>{t('brand.Table.i_have_it')}</Button></div>
  </aside>;
}

function LocationForm({ api, location, keys, groups, close, saved }: {
  api: Brand; location?: Location; keys: string[]; groups: Group[]; close: () => void; saved: (made: Invitation[]) => void;
}) {
  const [start] = useState({ name: location?.name ?? '', groups: location?.groups.join(', ') ?? '', values: location?.values ?? {}, trusted: location?.trusted ?? false, zone: location?.zone ?? siteZone() });
  const [draft, setDraft] = useState(start);
  const [busy, setBusy] = useState(false);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(differs(draft, start));
  const set = (more: Partial<typeof start>) => { errors.clear(); setDraft({ ...draft, ...more }); };
  const dismiss = () => { if (mayClose()) close(); };
  return <Dialog title={location ? t('brand.Table.edit', { name: location.name }) : t('locations.HeadOffice.new')} class="brand-form" onDismiss={dismiss}>
    <form onSubmit={async (event) => {
      event.preventDefault();
      setBusy(true);
      try {
        const one = { ...draft, id: location?.id, ...(location?.state === 'joined' && { zone: undefined }), name: draft.name.trim(), groups: draft.groups.split(/[,;]/).map((group) => group.trim()).filter(Boolean) };
        const { invitations } = await api.put<{ invitations: Invitation[] }>('/locations', { locations: [one] });
        done();
        saved(invitations);
      } catch (cause) {
        errors.fail(cause);
        setBusy(false);
      }
    }}>
      <label>{t('brand.Table.name')}
        <Input required maxLength={100} value={draft.name} onInput={(e) => set({ name: e.currentTarget.value })} {...errors.at('name')} />
        {errors.note('name')}
      </label>
      <label>{t('locations.HeadOffice.groups')}
        <Input value={draft.groups} list="brand-groups" onInput={(e) => set({ groups: e.currentTarget.value })} {...errors.at('groups', 'groups-help')} />
        <datalist id="brand-groups">{groups.map(({ id, name }) => <option key={id} value={name} />)}</datalist>
        {errors.note('groups')}
        <small id="groups-help">{t('brand.Table.such_as_texas_with_parking')}</small>
      </label>
      {keys.map((key) => <label key={key}>{`{${key}}`}
        <Input maxLength={2000} value={draft.values[key] ?? ''} onInput={(e) => set({ values: { ...draft.values, [key]: e.currentTarget.value } })} {...errors.at('values')} />
      </label>)}
      {errors.note('values')}
      {location?.state === 'joined' ? <p><strong>{t('brand.Table.zone')}</strong> {zoneText(location.zone)}. {t('brand.Table.zone_there')}</p> : <label>{t('brand.Table.zone')}
        <Select value={draft.zone} onChange={(e) => set({ zone: e.currentTarget.value })} {...errors.at('zone', 'zone-help')}>
          {zones(draft.zone).map((each) => <option key={each} value={each}>{each === draft.zone ? zoneName(each) : zoneText(each)}</option>)}
        </Select>
        {errors.note('zone')}
        <small id="zone-help">{t('brand.Table.zone_help')}</small>
      </label>}
      <label class="check">
        <input type="checkbox" checked={draft.trusted} onChange={(e) => set({ trusted: e.currentTarget.checked })} />
        <span>{t('brand.Table.it_switches_services_on_and')}<small>{t('brand.Table.otherwise_it_asks_and_nothing')}</small></span>
      </label>
      <div class="confirm-actions">
        <Button disabled={busy} onClick={dismiss}>{t('brand.Table.cancel')}</Button>
        <Button variant="primary" type="submit" disabled={busy}>{location ? t('brand.Table.save') : t('brand.Table.add_location')}</Button>
        {errors.rest()}
      </div>
    </form>
  </Dialog>;
}
