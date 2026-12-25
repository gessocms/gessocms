import { useEffect, useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { Button, Input, Select, Table } from '../ui/controls';
import { auditQuery, detailText, eventName, NO_FILTER, subjectName, type AuditFilter } from './auditLogic';
import { readable } from '../ui/time';
import { LoadError } from '../ui/loaded';
import { Empty, Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { can } from '../state/role';
import { HostPart } from './hostParts';
import { t } from '../words';

interface Entry {
  id: number;
  at: number;
  event: string;
  actorId: string | null;
  actorName: string | null;
  subject: string | null;
  label: string | null;
  ip: string | null;
  detail: string | null;
  /** The API key that did it for the person. */
  via?: string | null;
  edits?: number;
  since?: number | null;
}
interface Batch {
  entries: Entry[];
  nextBefore: number | null;
  categories: string[];
}
interface Person {
  id: string;
  name: string;
}

const CATEGORIES: Record<string, string> = {
  access: t('pages.Audit.access'), people: t('pages.Audit.people'), content: t('pages.Audit.content'), publishing: t('pages.Audit.publishing'), reviews: t('pages.Audit.reviews'), settings: t('pages.Audit.settings'), data: t('pages.Audit.data'),
};
const title = (name: string) => CATEGORIES[name] ?? name;

/** Everything that was done on this server, for owners. */
export function Audit() {
  const [filter, setFilter] = useState<AuditFilter>(NO_FILTER);
  const [entries, setEntries] = useState<Entry[]>();
  const [next, setNext] = useState<number | null>(null);
  const [categories, setCategories] = useState<string[]>([]);
  const [people, setPeople] = useState<Person[]>([]);
  const [busy, setBusy] = useState(false);
  const [failed, fail] = useState(false);
  const latest = useRef(0);

  async function load(wanted: AuditFilter, before?: number) {
    const mine = ++latest.current;
    setBusy(true);
    fail(false);
    try {
      const batch = await request<Batch>('/audit' + auditQuery(wanted, before));
      // A slower answer to an older filter must not replace a newer one.
      if (mine !== latest.current) return;
      setEntries((old) => (before === undefined ? batch.entries : [...(old ?? []), ...batch.entries]));
      setNext(batch.nextBefore);
      setCategories(batch.categories);
    } catch {
      if (mine === latest.current) fail(true);
    } finally {
      if (mine === latest.current) setBusy(false);
    }
  }

  useEffect(() => {
    const timer = setTimeout(() => void load(filter), filter.text ? 250 : 0);
    return () => clearTimeout(timer);
  }, [filter]);
  useEffect(() => {
    // Only the list of names needs this, so the log works without it.
    fetch('/api/auth/users')
      .then((res) => (res.ok ? res.json() : { users: [] }))
      .then((data: { users: Person[] }) => setPeople(data.users))
      .catch(() => {});
  }, []);

  const set = (change: Partial<AuditFilter>) => setFilter((old) => ({ ...old, ...change }));
  const filtered = Object.values(filter).some(Boolean);
  return (
    <Screen class="settings-screen settings-wide" about={t('pages.Audit.sign_ins_changes_to_people')}
      actions={<a class="g-button" href={'/api/editor/audit.csv' + auditQuery(filter)} download>{t('pages.Audit.export_csv')}</a>}>
      <form class="settings-filters" role="search" onSubmit={(event) => event.preventDefault()}>
        <label>
          {t('pages.Audit.category')}
          <Select value={filter.category} onChange={(event) => set({ category: event.currentTarget.value })}>
            <option value="">{t('pages.Audit.everything')}</option>
            {categories.map((name) => (
              <option key={name} value={name}>
                {title(name)}
              </option>
            ))}
          </Select>
        </label>
        <label>
          {t('pages.Audit.person')}
          <Select value={filter.actor} onChange={(event) => set({ actor: event.currentTarget.value })}>
            <option value="">{t('pages.Audit.anyone')}</option>
            {people.map((person) => (
              <option key={person.id} value={person.id}>
                {person.name}
              </option>
            ))}
          </Select>
        </label>
        <label>
          {t('pages.Audit.from')}
          <Input
            type="date"
            value={filter.from}
            max={filter.until || undefined}
            onInput={(event) => set({ from: event.currentTarget.value })}
          />
        </label>
        <label>
          {t('pages.Audit.until')}
          <Input
            type="date"
            value={filter.until}
            min={filter.from || undefined}
            onInput={(event) => set({ until: event.currentTarget.value })}
          />
        </label>
        <label>
          {t('pages.Audit.search')}
          <Input
            type="search"
            maxLength={200}
            value={filter.text}
            onInput={(event) => set({ text: event.currentTarget.value })}
          />
        </label>
        <label class="check">
          <input
            type="checkbox"
            checked={filter.steps}
            onChange={(event) => set({ steps: event.currentTarget.checked })}
          />
          {t('pages.Audit.show_undone_edits_and_ai')}
        </label>
        {filtered && <Button onClick={() => setFilter(NO_FILTER)}>{t('pages.Audit.clear_filters')}</Button>}
      </form>
      {failed && <LoadError retry={() => void load(filter)}>{t('pages.Audit.failed')}</LoadError>}
      {!entries && busy && <Skeleton rows label={t('pages.Audit.loading_the_audit_log')} />}
      {entries?.length === 0 && <Empty title={filtered ? t('pages.Audit.nothing_matches_these_filters') : t('pages.Audit.nothing_recorded_yet')} />}
      {entries && entries.length > 0 && (
        <Table caption={t('pages.Audit.audit_log')}>
          <thead>
            <tr>
              <th scope="col">{t('pages.Audit.when')}</th>
              <th scope="col">{t('pages.Audit.what')}</th>
              <th scope="col">{t('pages.Audit.who')}</th>
              <th scope="col">{t('pages.Audit.on')}</th>
              <th scope="col">{t('pages.Audit.detail')}</th>
              <th scope="col">{t('pages.Audit.address')}</th>
            </tr>
          </thead>
          <tbody>
            {entries.map((entry) => (
              <tr key={entry.id}>
                <td>
                  <time dateTime={new Date(entry.at).toISOString()}>
                    {readable(entry.at)}
                  </time>
                </td>
                <td title={entry.event}>{eventName(entry.event)}</td>
                <td title={entry.actorId ?? undefined}>{entry.actorName ?? (entry.actorId ? t('pages.Audit.former_member') : '—')}{entry.via && <><br /><small>{t('pages.Audit.through', { via: entry.via })}</small></>}</td>
                <td title={entry.subject ?? undefined}>{entry.event.startsWith('change.') && entry.subject ? <a href={'?change=' + encodeURIComponent(entry.subject)}>{subjectName(entry) || t('suggest.title')}</a> : subjectName(entry) || '—'}</td>
                <td>{detailText(entry)}</td>
                <td>{entry.ip ?? ''}</td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
      {next !== null && (
        <Button disabled={busy} onClick={() => void load(filter, next)}>
          {t('pages.Audit.older_entries')}
        </Button>
      )}
      {can('manageSettings') && <HostPart part="KeepLog" />}
    </Screen>
  );
}
