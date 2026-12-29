import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { getCollection } from '../collections/api';
import { BulkBar } from '../collections/Bulk';
import { collectionsChanged } from '../collections/changed';
import { itemUrl, NO_NAMES } from '../collections/model';
import { lower, singular } from '../collections/model';
import { newItemUrl } from '../collections/newItem';
import type { RowSource } from '../collections/rows';
import { viewUrl } from '../pages/views';
import { can } from '../state/role';
import { Button, Dialog, Input, Select, Table } from '../ui/controls';
import { Badge, Empty, Skeleton, type Tone } from '../ui/kit';
import { LoadError, Problem, startAgain, useLoaded, useScreen } from '../ui/loaded';
import { announce } from '../ui/notice';
import { follow, go, useSearch } from '../ui/route';
import { Screen } from '../ui/Screen';
import { t } from '../words';
import { LANGUAGE } from '../words/speak';
import { Added } from './Added';
import { ChangeForm } from './ChangeForm';
import { Changes } from './Changes';
import { ChooseColumns, nameOf, type Choice, type Read as Column } from './ChooseColumns';
import { byName } from './say';
import { inWords, live, read, send, tableUrl, type Overview, type Row, type Rules, type Where } from './model';
import { Services } from './Services';
import type { Shown } from '../brand/Brand';
import '../collections/collections.css';
import './locations.css';

const LISTED = 100;
export const STATES: Record<Row['state'], [string, Tone]> = {
  live: [t('locations.state.live'), 'good'], waiting: [t('locations.state.waiting'), 'plan'], draft: [t('locations.state.draft'), 'plain'],
};

const loadBrand = () => {
  const url = './brand.js';
  return (import.meta.env.DEV ? import('../brand/Brand') : (import(/* @vite-ignore */ url) as Promise<typeof import('../brand/Brand')>)).then((mod) => mod.Brand);
};
/** Locations with a website of their own, on the same screen. */
function Websites(props: { siteId: string } & Shown) {
  const { screen: Brand, failed } = useScreen(loadBrand);
  if (Brand) return <Brand {...props} />;
  const wait = failed ? <LoadError retry={startAgain}>{t('pages.frame.failed')}</LoadError> : <Skeleton rows label={t('locations.HeadOffice.loading')} />;
  return props.below ? wait : <Screen>{wait}</Screen>;
}

/**
 * All locations of a chain on one screen, for head office. Somebody of one location gets theirs.
 * With `brand` there can be locations with a website of their own beside those with a page here.
 */
export function HeadOffice({ siteId, brand }: { siteId: string; brand?: boolean }) {
  const view = new URLSearchParams(useSearch()).get('view') ?? '';
  const all = useLoaded((signal) => read<Overview>(siteId, '', signal), [siteId]);
  const found = all.value;
  const mine = found && !found.head ? found.rows : undefined;
  // Whoever has one location never needs a list of it.
  useEffect(() => {
    if (mine?.length === 1) go(itemUrl(mine[0].id));
  }, [mine]);
  if (!found || mine?.length === 1) {
    return <Screen>{all.error ? <Problem retry={all.reload}>{all.error}</Problem> : <Skeleton rows label={t('locations.HeadOffice.loading')} />}</Screen>;
  }
  if (brand && (!found.collection || view === 'shared' || view === 'send')) {
    return <Websites siteId={siteId} view={view}>{found.on && !found.collection && <SetUp siteId={siteId} done={() => { collectionsChanged(); all.reload(); }} />}</Websites>;
  }
  if (!found.on) return <Screen><Empty title={t('locations.HeadOffice.off')}>{t('locations.HeadOffice.off_help')}</Empty></Screen>;
  if (!found.collection) return <Screen><SetUp siteId={siteId} done={() => { collectionsChanged(); all.reload(); }} /></Screen>;
  if (mine) return <Screen about={t('locations.HeadOffice.yours')}><List siteId={siteId} all={found} reload={all.reload} /></Screen>;
  const props: ViewProps = { siteId, all: found, reload: all.reload, websites: brand && <Websites key={view} siteId={siteId} view={view} below /> };
  if (view === 'changes') return <Changes {...props} />;
  if (view === 'services') return <Services {...props} />;
  if (view === 'added') return <Added {...props} />;
  return <Locations {...props} />;
}

export interface ViewProps {
  siteId: string;
  all: Overview;
  reload: () => void;
  /** The same about locations with a website of their own, if there is a brand. */
  websites?: ComponentChildren;
}
/** Says of which locations the first part speaks, once there are both. */
export const PagesTitle = ({ of }: { of: ViewProps }) => (of.websites ? <h2 class="loc-title">{t('locations.HeadOffice.with_a_page')}</h2> : null);

function SetUp({ siteId, done }: { siteId: string; done: () => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  if (!can('manageSettings')) return <Empty title={t('locations.HeadOffice.none')}>{t('locations.HeadOffice.ask_owner')}</Empty>;
  return (
    <Empty title={t('locations.HeadOffice.none')} action={
      <>
        <Button variant="primary" disabled={busy} onClick={() => {
          wait(true);
          live(siteId, 'POST', '/setup', { language: LANGUAGE }).then((made) => made && done(), (cause) => fail(messageOf(cause))).finally(() => wait(false));
        }}>{t('locations.HeadOffice.set_up')}</Button>
        {error && <Problem>{error}</Problem>}
      </>
    }>{t('locations.HeadOffice.set_up_help')}</Empty>
  );
}

function Locations(props: ViewProps) {
  const { siteId, all, reload, websites } = props;
  const [changing, change] = useState<Where>();
  const [importing, load] = useState(false);
  const [ruling, rule] = useState(false);
  const collection = all.collection!;
  return (
    <Screen
      about={t('locations.HeadOffice.about')}
      actions={
        <>
          {can('manageSettings') && <Button onClick={() => rule(true)}>{t('locations.HeadOffice.rules')}</Button>}
          <Button onClick={() => load(true)}>{t('locations.HeadOffice.table')}</Button>
          {can('edit') && <Button onClick={() => go(newItemUrl(collection.id))}>{t('collections.Home.new', { c: lower(singular(collection)) })}</Button>}
          {can('publish') && all.rows.length > 0 && <Button variant="primary" onClick={() => change({ how: 'all' })}>{t('locations.HeadOffice.change')}</Button>}
        </>
      }
    >
      <PagesTitle of={props} />
      {all.rows.length === 0
        ? <Empty title={t('locations.HeadOffice.empty')}>{t('locations.HeadOffice.empty_help')}</Empty>
        : <List siteId={siteId} all={all} reload={reload} change={can('publish') ? change : undefined} />}
      {changing && <ChangeForm siteId={siteId} all={all} where={changing} close={() => change(undefined)} done={() => { change(undefined); reload(); go(viewUrl('changes')); }} />}
      {importing && <TableDialog siteId={siteId} close={() => load(false)} done={reload} />}
      {ruling && <RulesDialog siteId={siteId} rules={all.rules} close={() => rule(false)} done={() => { rule(false); reload(); }} />}
      {websites}
    </Screen>
  );
}

function List({ siteId, all, reload, change }: ViewProps & { change?: (where: Where) => void }) {
  const [query, search] = useState('');
  const [group, only] = useState('');
  const [state, being] = useState('');
  const [picked, pick] = useState<ReadonlySet<string>>(new Set());
  const [shown, more] = useState(LISTED);
  const words = query.trim().toLowerCase();
  const rows = byName(all.rows).filter((row) => (!words || `${row.name} ${row.address}`.toLowerCase().includes(words))
    && (!group || row.groups.includes(group)) && (!state || (state === 'own' ? row.own > 0 : row.state === state)));
  const names = new Map(all.groups.map(({ id, name }) => [id, name]));
  const chosen = rows.filter(({ id }) => picked.has(id));
  const some = !!change && chosen.length > 0;
  const type = useLoaded((signal) => (some ? getCollection(all.collection!.id, signal) : Promise.resolve(undefined)), [some]);
  const toggle = (ids: string[], on: boolean) => pick(new Set(on ? [...picked, ...ids] : [...picked].filter((id) => !ids.includes(id))));
  return (
    <>
      <div class="loc-filter">
        <Input type="search" aria-label={t('locations.Where.find')} placeholder={t('locations.Where.find')} value={query} onInput={(event) => search(event.currentTarget.value)} />
        {all.groups.length > 0 && (
          <Select aria-label={t('locations.HeadOffice.group')} value={group} onChange={(event) => only(event.currentTarget.value)}>
            <option value="">{t('locations.HeadOffice.all_groups')}</option>
            {all.groups.map(({ id, name, count }) => <option key={id} value={id}>{name} ({count})</option>)}
          </Select>
        )}
        <Select aria-label={t('locations.HeadOffice.state')} value={state} onChange={(event) => being(event.currentTarget.value)}>
          <option value="">{t('locations.HeadOffice.any_state')}</option>
          {Object.entries(STATES).map(([id, [name]]) => <option key={id} value={id}>{name}</option>)}
          {all.head && <option value="own">{t('locations.HeadOffice.with_own')}</option>}
        </Select>
        <span role="status">{t('locations.HeadOffice.count', { count: rows.length })}</span>
        {change && chosen.length > 0 && (
          <Button onClick={() => change({ how: 'only', places: chosen.map(({ id }) => id) })}>{t('locations.HeadOffice.change_picked', { count: chosen.length })}</Button>
        )}
      </div>
      <Table caption={all.collection!.name} class="loc-table">
        <thead>
          <tr>
            {change && <th scope="col" class="loc-check"><input type="checkbox" aria-label={t('locations.HeadOffice.pick_all')} checked={rows.length > 0 && chosen.length === rows.length} onChange={(event) => toggle(rows.map(({ id }) => id), event.currentTarget.checked)} /></th>}
            <th scope="col">{t('locations.HeadOffice.location')}</th>
            <th scope="col">{t('locations.HeadOffice.groups')}</th>
            <th scope="col">{t('locations.HeadOffice.state')}</th>
            <th scope="col">{t('locations.HeadOffice.own')}</th>
          </tr>
        </thead>
        <tbody>
          {rows.slice(0, shown).map((row) => (
            <tr key={row.id}>
              {change && <td class="loc-check"><input type="checkbox" aria-label={t('locations.HeadOffice.pick', { name: row.name })} checked={picked.has(row.id)} onChange={(event) => toggle([row.id], event.currentTarget.checked)} /></td>}
              <td><a href={itemUrl(row.id)} onClick={follow}>{row.name}</a><small>{row.address}</small></td>
              <td>{row.groups.map((id) => names.get(id) ?? id).join(', ')}</td>
              <td><Badge tone={STATES[row.state][1]}>{STATES[row.state][0]}</Badge></td>
              <td>{ownOf(row)}</td>
            </tr>
          ))}
        </tbody>
      </Table>
      {some && type.value && (
        <BulkBar
          collection={type.value} siteId={siteId} actions={['publish', 'unpublish', 'trash']} total={rows.length} source={sourceOf(chosen)}
          selection={{ all: false, ids: new Set(chosen.map(({ id }) => id)) }} clear={() => pick(new Set())}
          done={() => { pick(new Set()); reload(); }}
        />
      )}
      {rows.length > shown && <Button onClick={() => more(shown + LISTED)}>{t('locations.HeadOffice.more', { count: rows.length - shown })}</Button>}
    </>
  );
}

/** What the question about several of them needs to know. */
const sourceOf = (rows: Row[]): RowSource => ({
  total: rows.length, error: '', busy: false, stale: false, names: NO_NAMES,
  row: (at) => rows[at] && ({ id: rows[at].id, title: rows[at].name } as ReturnType<RowSource['row']>),
  ensure: () => {}, reload: () => {}, shift: () => {}, idsOf: (from, to) => Promise.resolve(rows.slice(from, to).map(({ id }) => id)),
});

/** `2 own versions, 1 section`. */
const ownOf = ({ own, added, pages }: Row) => [
  own > 0 && t('locations.HeadOffice.versions', { count: own }),
  added > 0 && t('locations.HeadOffice.sections', { count: added }),
  pages > 0 && t('locations.HeadOffice.pages', { count: pages }),
].filter(Boolean).join(', ');

/** `rows` are the first lines with the same problem, `count` is how many have it. */
interface Problem { row: number; rows?: number[]; count?: number; field: string; message: string }
interface Read { read: Column[]; choices: Choice[]; nameless: boolean; rows: number; new: number; changed: number; problems: Problem[]; problem_count: number; unknown: string[]; written: string[] }

/** All facts in one table: out to a spreadsheet, and back after a look at what it would change. */
export function TableDialog({ siteId, close, done }: { siteId: string; close: () => void; done: () => void }) {
  const [csv, take] = useState('');
  const [found, look] = useState<Read>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const file = useRef<HTMLInputElement>(null);
  /** What somebody said the columns are, by their names in the file. */
  const [chosen, choose] = useState<Record<string, string>>({});
  const ask = async (text: string, apply: boolean, columns = chosen) => {
    wait(true);
    fail('');
    try {
      const answer = await send<Read>(siteId, 'POST', '/table', { csv: text, apply, columns });
      if (!apply) return look(answer);
      announce(t('locations.HeadOffice.written', { count: answer.written.length }));
      done();
      close();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  };
  const nothing = found && !found.new && !found.changed;
  return (
    <Dialog title={t('locations.HeadOffice.table')} onDismiss={close}>
      <div class="stack">
        <p>{t('locations.HeadOffice.table_help')}</p>
        <div class="loc-row">
          <a class="g-button" href={tableUrl(siteId)} download>{t('locations.HeadOffice.table_out')}</a>
          {can('edit') && <Button disabled={busy} onClick={() => file.current?.click()}>{t('locations.HeadOffice.table_in')}</Button>}
          <input ref={file} type="file" accept=".csv,text/csv" hidden onChange={(event) => {
            const picked = event.currentTarget.files?.[0];
            event.currentTarget.value = '';
            void picked?.text().then((text) => { take(text); choose({}); look(undefined); void ask(text, false, {}); });
          }} />
        </div>
        {busy && <p role="status">{t('locations.HeadOffice.table_reading')}</p>}
        {error && <Problem>{error}</Problem>}
        {found?.nameless && <p role="status">{t('locations.HeadOffice.table_nameless')}</p>}
        {/* It stays while a column is chosen, so that nobody loses the place. */}
        {found && !!found.read.length && <ChooseColumns list={found.read} choices={found.choices} choose={(column, key) => {
          const columns = { ...chosen, [column]: key };
          // One thing stands in one column.
          for (const other of found.read) if (key && other.column !== column && other.key === key) columns[other.column] = '';
          choose(columns);
          void ask(csv, false, columns);
        }} />}
        {found && !busy && (
          <div role="status" class="stack">
            {!found.nameless && <p>{nothing && !found.problem_count ? t('locations.HeadOffice.table_same') : t('locations.HeadOffice.table_found', { changed: found.changed, added: found.new })}</p>}
            {found.unknown.length > 0 && <p>{t('locations.HeadOffice.table_unknown', { names: found.unknown.join(', ') })}</p>}
            {found.problem_count > 0 && (
              <>
                <p>{t('locations.HeadOffice.table_problems', { count: found.problem_count })}</p>
                <ul>{found.problems.map(({ row, rows, count = 1, field: key, message }) => {
                  const field = nameOf(found.choices.find((one) => one.key === key) ?? { key, name: null });
                  return <li key={`${row} ${key}`}>{rows
                    ? t('locations.HeadOffice.table_lines', { rows: rows.join(', ') + (count > rows.length ? ' …' : ''), field, message })
                    : t('locations.HeadOffice.table_line', { row, field, message })}</li>;
                })}</ul>
              </>
            )}
            <div class="confirm-actions">
              <Button onClick={close}>{t('locations.Parts.cancel')}</Button>
              <Button variant="primary" disabled={nothing || found.problem_count > 0} onClick={() => void ask(csv, true)}>{t('locations.HeadOffice.table_save')}</Button>
            </div>
            {!found.problem_count && !nothing && <small>{t('locations.HeadOffice.table_drafts')}</small>}
          </div>
        )}
      </div>
    </Dialog>
  );
}

function RulesDialog({ siteId, rules, close, done }: { siteId: string; rules: Rules; close: () => void; done: () => void }) {
  const [draft, set] = useState(rules);
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const lines: [keyof Rules, string][] = [
    ['ask', t('locations.HeadOffice.rule_ask')],
    ['own_prices', t('locations.HeadOffice.rule_prices')],
    ['own_services', t('locations.HeadOffice.rule_services')],
    ['own_pages', t('locations.HeadOffice.rule_pages')],
  ];
  return (
    <Dialog title={t('locations.HeadOffice.rules')} onDismiss={close}>
      <form class="stack" onSubmit={(event) => {
        event.preventDefault();
        wait(true);
        live(siteId, 'PUT', '/rules', { rules: draft }).then((saved) => saved && done(), (cause) => fail(messageOf(cause))).finally(() => wait(false));
      }}>
        {lines.map(([key, label]) => (
          <label class="check" key={key}>
            <input type="checkbox" checked={draft[key]} onChange={(event) => set({ ...draft, [key]: event.currentTarget.checked })} /> {label}
          </label>
        ))}
        <p>{t('locations.HeadOffice.rules_people')}</p>
        <small>{t('locations.HeadOffice.rules_live')}</small>
        {error && <Problem>{error}</Problem>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('locations.Parts.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy}>{t('locations.Parts.save_live')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

export { inWords };
