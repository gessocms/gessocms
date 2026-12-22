import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { Button, Input, Select, Table } from '../ui/controls';
import { auditQuery, detailText, eventName, NO_FILTER, subjectName, type AuditFilter } from './auditLogic';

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

const title = (name: string) => name.charAt(0).toUpperCase() + name.slice(1);

/** Everything that was done on this server, for owners. */
export function Audit() {
  const [filter, setFilter] = useState<AuditFilter>(NO_FILTER);
  const [entries, setEntries] = useState<Entry[]>();
  const [next, setNext] = useState<number | null>(null);
  const [categories, setCategories] = useState<string[]>([]);
  const [people, setPeople] = useState<Person[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const latest = useRef(0);

  async function load(wanted: AuditFilter, before?: number) {
    const mine = ++latest.current;
    setBusy(true);
    setError('');
    try {
      const batch = await request<Batch>('/audit' + auditQuery(wanted, before));
      // A slower answer to an older filter must not replace a newer one.
      if (mine !== latest.current) return;
      setEntries((old) => (before === undefined ? batch.entries : [...(old ?? []), ...batch.entries]));
      setNext(batch.nextBefore);
      setCategories(batch.categories);
    } catch (cause) {
      if (mine === latest.current) setError(messageOf(cause));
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
    <section class="settings-panel settings-wide">
      <header class="settings-toolbar">
        <p>Sign-ins, changes to people and settings, publishing, deletions and exports. Entries cannot be changed here.
          The export has the entries that you see.</p>
        <a class="g-button g-button--secondary" href={'/api/editor/audit.csv' + auditQuery(filter)} download>
          Export CSV
        </a>
      </header>
      <form class="settings-filters" role="search" onSubmit={(event) => event.preventDefault()}>
        <label>
          Category
          <Select value={filter.category} onChange={(event) => set({ category: event.currentTarget.value })}>
            <option value="">Everything</option>
            {categories.map((name) => (
              <option key={name} value={name}>
                {title(name)}
              </option>
            ))}
          </Select>
        </label>
        <label>
          Person
          <Select value={filter.actor} onChange={(event) => set({ actor: event.currentTarget.value })}>
            <option value="">Anyone</option>
            {people.map((person) => (
              <option key={person.id} value={person.id}>
                {person.name}
              </option>
            ))}
          </Select>
        </label>
        <label>
          From
          <Input
            type="date"
            value={filter.from}
            max={filter.until || undefined}
            onInput={(event) => set({ from: event.currentTarget.value })}
          />
        </label>
        <label>
          Until
          <Input
            type="date"
            value={filter.until}
            min={filter.from || undefined}
            onInput={(event) => set({ until: event.currentTarget.value })}
          />
        </label>
        <label>
          Search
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
          Show undone edits and AI suggestions
        </label>
        {filtered && <Button onClick={() => setFilter(NO_FILTER)}>Clear filters</Button>}
      </form>
      {error && (
        <p role="alert">
          {error} <Button onClick={() => void load(filter)}>Retry</Button>
        </p>
      )}
      {!entries && busy && <p role="status">Loading the audit log…</p>}
      {entries?.length === 0 && <p>{filtered ? 'Nothing matches these filters.' : 'Nothing recorded yet.'}</p>}
      {entries && entries.length > 0 && (
        <Table caption="Audit log">
          <thead>
            <tr>
              <th scope="col">When</th>
              <th scope="col">What</th>
              <th scope="col">Who</th>
              <th scope="col">On</th>
              <th scope="col">Detail</th>
              <th scope="col">Address</th>
            </tr>
          </thead>
          <tbody>
            {entries.map((entry) => (
              <tr key={entry.id}>
                <td>
                  <time dateTime={new Date(entry.at).toISOString()}>
                    {new Date(entry.at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'medium' })}
                  </time>
                </td>
                <td title={entry.event}>{eventName(entry.event)}</td>
                <td title={entry.actorId ?? undefined}>{entry.actorName ?? (entry.actorId ? 'Former member' : '—')}</td>
                <td title={entry.subject ?? undefined}>{subjectName(entry) || '—'}</td>
                <td>{detailText(entry)}</td>
                <td>{entry.ip ?? ''}</td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
      {next !== null && (
        <Button disabled={busy} onClick={() => void load(filter, next)}>
          Older entries
        </Button>
      )}
    </section>
  );
}
