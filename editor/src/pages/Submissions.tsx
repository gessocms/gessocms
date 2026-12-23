import { readable } from '../ui/time';
import { useEffect, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { Button, Dialog, Table } from '../ui/controls';
import type { SiteForm } from './Forms';
import { csvUrl, deletionBatches, type Removal } from './formsLogic';

interface Submission { id: number; createdAt: number; answers: string[] }
interface Batch { submissions: Submission[]; nextBefore: number | null }

/** Responses to one form, for owners: read, export and delete. */
export function Submissions({ form, path }: { form: SiteForm; path: string }) {
  const [rows, setRows] = useState<Submission[]>();
  const [next, setNext] = useState<number | null>(null);
  const [chosen, choose] = useState<ReadonlySet<number>>(new Set());
  const [removal, confirmRemoval] = useState<Removal>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await action();
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }
  const load = (before?: number) => run(async () => {
    const batch = await request<Batch>(path + (before === undefined ? '' : '?before=' + before));
    setRows(old => before === undefined ? batch.submissions : [...(old ?? []), ...batch.submissions]);
    setNext(batch.nextBefore);
  });
  useEffect(() => void load(), [path]);

  const remove = (which: Removal) => run(async () => {
    let deleted = 0;
    for (const body of deletionBatches(which)) {
      deleted += (await request<{ deleted: number }>(path + '/delete', { method: 'POST', body })).deleted;
    }
    if ('ids' in which) setRows(old => old?.filter(row => !which.ids.includes(row.id)));
    else {
      setRows([]);
      setNext(null);
    }
    choose(new Set());
    setNotice(deleted === 1 ? 'One response deleted.' : deleted + ' responses deleted.');
  });
  const toggle = (id: number, on: boolean) => {
    const after = new Set(chosen);
    if (on) after.add(id);
    else after.delete(id);
    choose(after);
  };
  const count = removal && ('all' in removal ? 'every response' : removal.ids.length === 1 ? 'this response' : removal.ids.length + ' responses');

  return <section class="site-forms-panel">
    {removal && <Dialog title="Delete responses" onDismiss={() => confirmRemoval(undefined)}>
      <p>Delete {count} to “{form.title}”? This cannot be undone.</p>
      <div class="confirm-actions">
        <Button onClick={() => confirmRemoval(undefined)}>Keep</Button>
        <Button variant="danger" onClick={() => { confirmRemoval(undefined); void remove(removal); }}>Delete</Button>
      </div>
    </Dialog>}
    <h2>{form.title} submissions</h2>
    <div class="site-forms-actions">
      <a class="g-button g-button--secondary" href={csvUrl(form.id)}>Export CSV</a>
      <Button disabled={busy || !chosen.size}
        onClick={() => confirmRemoval({ ids: [...chosen] })}>Delete selected{chosen.size > 0 && ' (' + chosen.size + ')'}</Button>
      <Button variant="danger" disabled={busy || !rows?.length} onClick={() => confirmRemoval({ all: true })}>Delete all</Button>
    </div>
    {error && <p role="alert">{error} {!rows && <Button onClick={() => void load()}>Retry</Button>}</p>}
    {notice && <p role="status">{notice}</p>}
    {!rows && busy && <p role="status">Loading submissions…</p>}
    {rows?.length === 0 && next === null && <p>No submissions yet.</p>}
    {rows && rows.length > 0 && <Table caption={`${form.title} submissions`}>
      <thead><tr>
        <th scope="col"><input type="checkbox" aria-label="Select all shown" checked={rows.every(row => chosen.has(row.id))}
          onChange={event => choose(new Set(event.currentTarget.checked ? rows.map(row => row.id) : []))} /></th>
        <th scope="col">Submitted</th>
        {form.fields.map((field, index) => <th scope="col" key={index}>{field.label}</th>)}
        <th scope="col">Actions</th>
      </tr></thead>
      <tbody>{rows.map(row => {
        const at = new Date(row.createdAt);
        return <tr key={row.id}>
          <td><input type="checkbox" aria-label={'Select the response of ' + readable(at)} checked={chosen.has(row.id)}
            onChange={event => toggle(row.id, event.currentTarget.checked)} /></td>
          <td><time dateTime={at.toISOString()}>{readable(at)}</time></td>
          {row.answers.map((answer, index) => <td key={index}>{answer}</td>)}
          <td><Button disabled={busy} aria-label={'Delete the response of ' + readable(at)}
            onClick={() => confirmRemoval({ ids: [row.id] })}>Delete</Button></td>
        </tr>;
      })}</tbody>
    </Table>}
    {next !== null && <Button disabled={busy} onClick={() => void load(next)}>Load more</Button>}
  </section>;
}
