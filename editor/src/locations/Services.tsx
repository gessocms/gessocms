import { useState } from 'preact/hooks';
import { useUnsaved } from '../ui/unsaved';
import { messageOf } from '../api/message';
import { itemUrl } from '../collections/model';
import { deskChanged } from '../pages/deskChanged';
import { can } from '../state/role';
import { Button, Dialog, Input, Select, Table } from '../ui/controls';
import { Badge, Empty, Field, Skeleton } from '../ui/kit';
import { Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { follow } from '../ui/route';
import { Screen } from '../ui/Screen';
import { plainDay, readable } from '../ui/time';
import { t } from '../words';
import { PagesTitle, type ViewProps } from './HeadOffice';
import { has, inWords, live, offers, read, today, type Offered, type Offers, type Question, type Row, type Where as At } from './model';
import { byName } from './say';
import { isSaid, Where } from './Where';

const LISTED = 100;

/** Who offers what: one table, and the questions of locations above it. */
export function Services(props: ViewProps) {
  const { siteId, all, reload, websites } = props;
  const got = useLoaded((signal) => read<Offers>(siteId, '/services', signal), [siteId]);
  const asked = useLoaded((signal) => read<{ requests: Question[] }>(siteId, '/requests', signal), [siteId]);
  const [query, search] = useState('');
  const [group, only] = useState('');
  const [about, look] = useState<Offered>();
  const [picked, pick] = useState<ReadonlySet<string>>(new Set());
  const [busy, wait] = useState(false);
  const [shown, more] = useState(LISTED);
  /** Boxes that somebody changed and did not publish: whether an entry is offered, by location and entry. */
  const [draft, put] = useState<ReadonlyMap<string, boolean>>(new Map());
  useUnsaved(draft.size > 0);
  const may = can('edit');
  const run = async (method: string, rest: string, body: unknown, said?: string, sent?: () => void) => {
    wait(true);
    try {
      const done = await live(siteId, method, rest, body, { sent });
      if (done !== undefined && said) announce(said);
      got.reload();
      asked.reload();
      if (rest === '/requests') deskChanged();
      reload();
      return done !== undefined;
    } catch (cause) {
      announce(messageOf(cause));
      return false;
    } finally {
      wait(false);
    }
  };
  const day = today();
  const words = query.trim().toLowerCase();
  const rows = byName(all.rows).filter((row) => (!words || `${row.name} ${row.address}`.toLowerCase().includes(words)) && (!group || row.groups.includes(group)));
  const entries = got.value?.entries.filter(({ owner }) => !owner) ?? [];
  const open = asked.value?.requests.filter(({ status }) => status === 'open') ?? [];
  const chosen = rows.filter(({ id }) => picked.has(id));
  const isOn = (entry: Offered, row: Row) => draft.get(row.id + ' ' + entry.id) ?? offers(got.value!, entry, row, day);
  const set = (some: Row[], entry: Offered, offered: boolean) => {
    const next = new Map(draft);
    for (const row of some) {
      if (offers(got.value!, entry, row, day) === offered) next.delete(row.id + ' ' + entry.id);
      else next.set(row.id + ' ' + entry.id, offered);
    }
    put(next);
  };
  /** One request for all locations and entries that get the same. */
  const publish = async () => {
    const groups = new Map<string, { locations: string[]; entries: string[]; offered: boolean | null }>();
    for (const [key, offered] of draft) {
      const [location, id] = key.split(' ') as [string, string];
      const row = all.rows.find((one) => one.id === location);
      const entry = entries.find((one) => one.id === id);
      if (!row || !entry) continue;
      // What the rule for all of them says anyway needs no decision of its own.
      const own = offered === has(entry.where, row) ? null : offered;
      const group = groups.get(`${id} ${own}`) ?? { locations: [], entries: [id], offered: own };
      group.locations.push(location);
      groups.set(`${id} ${own}`, group);
    }
    const bodies = new Map<string, { locations: string[]; entries: string[]; offered: boolean | null }>();
    for (const group of groups.values()) {
      const same = `${group.offered} ${group.locations.sort().join()}`;
      const body = bodies.get(same);
      if (body) body.entries.push(...group.entries);
      else bodies.set(same, group);
    }
    // All of them are one change, also for whoever approves it.
    const [first, ...others] = bodies.values();
    const sent = () => put(new Map());
    if (!first || !(await run('PUT', '/services', { ...first, ...(others.length && { more: others }) }, undefined, sent))) return;
    sent();
    announce(t('locations.Services.saved'));
  };
  return (
    <Screen about={t('locations.Services.about')}>
      <PagesTitle of={props} />
      {open.length > 0 && <Questions list={open} busy={busy} may={can('publish')} answer={(ids, yes, answer) => run('POST', '/requests', { ids, yes, answer }, yes ? approved(open.filter(({ id }) => ids.includes(id)), day) : t('locations.Services.declined'))} />}
      {!got.value ? got.error ? <Problem retry={got.reload}>{got.error}</Problem> : <Skeleton rows label={t('locations.Services.loading')} />
        : !entries.length || !all.rows.length ? <Empty title={t('locations.Services.none')}>{t('locations.Services.none_help')}</Empty>
        : (
          <>
            <div class="loc-filter">
              <Input type="search" aria-label={t('locations.Where.find')} placeholder={t('locations.Where.find')} value={query} onInput={(event) => search(event.currentTarget.value)} />
              {all.groups.length > 0 && (
                <Select aria-label={t('locations.HeadOffice.group')} value={group} onChange={(event) => only(event.currentTarget.value)}>
                  <option value="">{t('locations.HeadOffice.all_groups')}</option>
                  {all.groups.map(({ id, name, count }) => <option key={id} value={id}>{name} ({count})</option>)}
                </Select>
              )}
              <span role="status">{chosen.length ? t('locations.Services.picked', { count: chosen.length }) : t('locations.HeadOffice.count', { count: rows.length })}</span>
            </div>
            <Table caption={t('locations.Services.table')} class="loc-matrix">
              <thead>
                <tr>
                  <th scope="col">
                    <label class="check"><input type="checkbox" checked={rows.length > 0 && chosen.length === rows.length} onChange={(event) => pick(event.currentTarget.checked ? new Set(rows.map(({ id }) => id)) : new Set())} /> {t('locations.HeadOffice.location')}</label>
                  </th>
                  {entries.map((entry) => (
                    <th scope="col" key={entry.id}>
                      <button type="button" onClick={() => look(entry)} title={inWords(entry.where, all.groups, all.rows)}>{entry.title}</button>
                      {chosen.length > 0 && may && (
                        <span class="loc-bulk">
                          <Button disabled={busy} onClick={() => set(chosen, entry, true)}>{t('locations.Services.on')}</Button>
                          <Button disabled={busy} onClick={() => set(chosen, entry, false)}>{t('locations.Services.off')}</Button>
                        </span>
                      )}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {rows.slice(0, shown).map((row) => (
                  <tr key={row.id}>
                    <th scope="row"><label class="check"><input type="checkbox" checked={picked.has(row.id)} onChange={(event) => pick(new Set(event.currentTarget.checked ? [...picked, row.id] : [...picked].filter((id) => id !== row.id)))} /> <span>{row.name} <small>{row.town}</small></span></label></th>
                    {entries.map((entry) => {
                      const own = got.value!.offers[row.id]?.[entry.id];
                      const on = isOn(entry, row);
                      const changed = draft.has(row.id + ' ' + entry.id);
                      return (
                        <td key={entry.id} class={changed ? 'is-changed' : own ? 'is-own' : ''}>
                          <input type="checkbox" checked={on} disabled={busy || !may} aria-label={t('locations.Services.cell', { service: entry.title, location: row.name })}
                            onChange={(event) => set([row], entry, event.currentTarget.checked)} />
                          {own?.price && <small>{own.price}</small>}
                          {own?.from_day && own.from_day > day && <small>{t('locations.Parts.from', { day: plainDay(own.from_day) })}</small>}
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </Table>
            {rows.length > shown && <Button onClick={() => more(shown + LISTED)}>{t('locations.HeadOffice.more', { count: rows.length - shown })}</Button>}
            <Unpublished count={draft.size} busy={busy} undo={() => put(new Map())} publish={() => void publish()} />
          </>
        )}
      {about && got.value && <About entry={about} all={all} busy={busy} may={may} offers={got.value} close={() => look(undefined)}
        save={(where, clear) => void run('PUT', `/services/${about.id}`, { where, clear }, t('locations.Services.saved'), () => look(undefined)).then((done) => done && look(undefined))} />}
      {websites}
    </Screen>
  );
}

/** What was approved can wait for a day that a location named. */
const approved = (list: Question[], day: string) => {
  const later = list.map(({ from_day }) => from_day ?? '').filter((from) => from > day).sort();
  if (!later.length) return t('locations.Services.approved');
  return later.length === list.length && later[0] === later.at(-1)
    ? t('locations.Services.approved_later', { day: plainDay(later[0]!) })
    : t('locations.Services.approved_each');
};

/** What was ticked and is not online yet, with the way back and the way out. */
export function Unpublished({ count, busy, undo, publish }: { count: number; busy: boolean; undo: () => void; publish: () => void }) {
  if (!count) return null;
  return (
    <div class="loc-bar" role="region" aria-label={t('locations.Services.unpublished')}>
      <span role="status">{t('locations.Services.boxes', { count })}</span>
      <Button disabled={busy} onClick={undo}>{t('locations.Services.undo')}</Button>
      <Button variant="primary" disabled={busy} onClick={publish}>{can('publish') ? t('locations.Parts.save_live') : t('pages.ApprovalDialog.send_for_review')}</Button>
    </div>
  );
}

/** Which locations offer one service, for those that open later too. */
function About({ entry, all, offers: got, busy, may, close, save }: { entry: Offered; all: ViewProps['all']; offers: Offers; busy: boolean; may: boolean; close: () => void; save: (where: At, clear: boolean) => void }) {
  const [where, set] = useState(entry.where);
  const [clear, forget] = useState(false);
  const own = all.rows.filter((row) => typeof got.offers[row.id]?.[entry.id]?.offered === 'boolean').length;
  return (
    <Dialog title={entry.title} onDismiss={close}>
      <form class="stack" onSubmit={(event) => { event.preventDefault(); save(where, clear); }}>
        <Where nobody value={where} onChange={set} groups={all.groups} rows={all.rows} label={t('locations.Services.who')} />
        {own > 0 && <label class="check"><input type="checkbox" checked={clear} onChange={(event) => forget(event.currentTarget.checked)} /> {t('locations.Services.clear', { count: own })}</label>}
        <p><a href={itemUrl(entry.id)} onClick={follow}>{t('locations.Services.edit')}</a></p>
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !may || !isSaid(where, true)}>{can('publish') ? t('locations.Parts.save_live') : t('pages.ApprovalDialog.send_for_review')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

function Questions({ list, busy, may, answer }: { list: Question[]; busy: boolean; may: boolean; answer: (ids: string[], yes: boolean, text: string) => Promise<boolean> }) {
  const [declining, decline] = useState<string[]>();
  const [why, say] = useState('');
  return (
    <section class="loc-card">
      <div class="loc-head">
        <h2>{t('locations.Services.asked', { count: list.length })}</h2>
        {may && list.length > 1 && <Button disabled={busy} onClick={() => void answer(list.map(({ id }) => id), true, '')}>{t('locations.Services.approve_all')}</Button>}
      </div>
      <ul class="loc-list">
        {list.map((one) => (
          <li key={one.id}>
            <span class="loc-name">
              <span>{one.offered ? t('locations.Services.wants_on', { location: one.location, service: one.title ?? '' }) : t('locations.Services.wants_off', { location: one.location, service: one.title ?? '' })}</span>
              {one.from_day && <Badge tone="plan">{t('locations.Parts.from', { day: plainDay(one.from_day) })}</Badge>}
              {one.reason && <q>{one.reason}</q>}
              <small>{one.asked_name ? `${one.asked_name}, ` : ''}{readable(one.asked_at)}</small>
            </span>
            {may && <span class="loc-row">
              <Button variant="primary" disabled={busy} onClick={() => void answer([one.id], true, '')}>{t('locations.Services.approve')}</Button>
              <Button disabled={busy} onClick={() => { say(''); decline([one.id]); }}>{t('locations.Services.decline')}</Button>
            </span>}
          </li>
        ))}
      </ul>
      {declining && (
        <Dialog title={t('locations.Services.decline')} onDismiss={() => decline(undefined)}>
          <form class="stack" onSubmit={(event) => { event.preventDefault(); void answer(declining, false, why).then((done) => done && decline(undefined)); }}>
            <Field label={t('locations.Services.why')}>{(props) => <Input {...props} autofocus maxLength={1000} value={why} onInput={(event) => say(event.currentTarget.value)} />}</Field>
            <div class="confirm-actions">
              <Button disabled={busy} onClick={() => decline(undefined)}>{t('locations.Parts.cancel')}</Button>
              <Button variant="primary" type="submit" disabled={busy}>{t('locations.Services.decline')}</Button>
            </div>
          </form>
        </Dialog>
      )}
    </section>
  );
}
