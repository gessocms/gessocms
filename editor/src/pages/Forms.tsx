import { useEffect, useState } from 'preact/hooks';
import { fetchStatus } from '../auth/api';
import { Button, Input, Select, Table } from '../ui/controls';
import { headers } from './api';

type Kind = 'text' | 'email' | 'textarea';
interface Field { label: string; kind: Kind; required: boolean }
interface DraftField extends Field { key: number }
interface SiteForm { id: string; title: string; fields: Field[]; active: boolean }
interface Submission { id: number; createdAt: number; answers: string[] }
interface Submissions { submissions: Submission[]; nextBefore: number | null }

const initialField: DraftField = { key: 0, label: '', kind: 'text', required: true };
const publicUrl = (id: string) => new URL('/forms/' + encodeURIComponent(id), location.origin).href;

async function request<T>(path: string, signal: AbortSignal, method = 'GET', body?: unknown): Promise<T> {
  const response = await fetch(path, {
    method, signal, headers: headers(document.cookie),
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) {
    const problem = await response.json().catch(() => null);
    throw new Error(typeof problem?.message === 'string' ? problem.message : 'The request failed. Please try again.');
  }
  return response.status === 204 ? undefined as T : response.json();
}

export function Forms({ siteId, writer }: { siteId: string; writer: boolean }) {
  return <SiteForms key={siteId} siteId={siteId} writer={writer} />;
}

function SiteForms({ siteId, writer }: { siteId: string; writer: boolean }) {
  const [forms, setForms] = useState<SiteForm[]>();
  const [owner, setOwner] = useState(false);
  const [title, setTitle] = useState('');
  const [fields, setFields] = useState([initialField]);
  const [nextKey, setNextKey] = useState(1);
  const [creating, setCreating] = useState(false);
  const [selected, setSelected] = useState<SiteForm>();
  const [entries, setEntries] = useState<Submissions>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [controller] = useState(() => new AbortController());
  const signal = controller.signal;
  const base = '/api/editor/sites/' + encodeURIComponent(siteId) + '/forms';

  async function refresh() {
    const data = await request<{ forms: SiteForm[] }>(base, signal);
    setForms(data.forms);
  }

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await action();
    } catch (cause) {
      if (!signal.aborted) setError(cause instanceof Error ? cause.message : 'The request failed.');
    } finally {
      if (!signal.aborted) setBusy(false);
    }
  }

  useEffect(() => {
    void run(refresh);
    void fetchStatus().then(status => {
      if (!signal.aborted) setOwner(status.user?.role === 'owner');
    }).catch(() => {
      if (!signal.aborted) setError('Couldn’t check submission access. Refresh to try again.');
    });
    return () => controller.abort();
  }, []);

  function updateField(key: number, change: Partial<Field>) {
    setFields(previous => previous.map(field => field.key === key ? { ...field, ...change } : field));
  }

  function loadEntries(form: SiteForm, before?: number) {
    void run(async () => {
      if (before === undefined) {
        setSelected(form);
        setEntries(undefined);
      }
      const path = `${base}/${encodeURIComponent(form.id)}/submissions${before === undefined ? '' : '?before=' + before}`;
      const batch = await request<Submissions>(path, signal);
      setEntries(previous => ({
        ...batch,
        submissions: before === undefined ? batch.submissions : [...(previous?.submissions ?? []), ...batch.submissions],
      }));
    });
  }

  return <section class="site-forms">
    <header class="site-forms-heading">
      <h1>Forms</h1>
      {writer && !creating && <Button variant="primary" disabled={busy || !forms} onClick={() => setCreating(true)}>New form</Button>}
    </header>
    {error && <p role="alert">{error} {!forms && <Button onClick={() => void run(refresh)}>Retry</Button>}</p>}
    {notice && <p role="status">{notice}</p>}
    {writer && creating && <form class="site-forms-panel" onSubmit={event => {
      event.preventDefault();
      void run(async () => {
        const form = await request<SiteForm>(base, signal, 'POST', {
          title, fields: fields.map(({ label, kind, required }) => ({ label, kind, required })),
        });
        setForms(previous => [form, ...(previous ?? [])]);
        setTitle('');
        setFields([initialField]);
        setCreating(false);
        setNotice('Form created.');
      });
    }}>
      <h2>New form</h2>
      <label>Form name <Input value={title} required maxLength={100} onInput={event => setTitle(event.currentTarget.value)} /></label>
      <div class="site-forms-fields">
        {fields.map((field, index) => <fieldset class="site-forms-field" key={field.key}>
          <legend>Field {index + 1}</legend>
          <label>Label <Input value={field.label} required maxLength={80} onInput={event => updateField(field.key, { label: event.currentTarget.value })} /></label>
          <label>Type <Select value={field.kind} onChange={event => updateField(field.key, { kind: event.currentTarget.value as Kind })}>
            <option value="text">Short answer</option><option value="email">Email</option><option value="textarea">Long answer</option>
          </Select></label>
          <label class="site-forms-checkbox"><input type="checkbox" checked={field.required} onChange={event => updateField(field.key, { required: event.currentTarget.checked })} /> Required</label>
          <Button disabled={fields.length === 1} aria-label={`Remove field ${index + 1}`}
            onClick={() => setFields(previous => previous.filter(item => item.key !== field.key))}>Remove</Button>
        </fieldset>)}
      </div>
      <div class="site-forms-actions">
        <Button disabled={fields.length >= 12} onClick={() => {
          setFields(previous => [...previous, { ...initialField, key: nextKey }]);
          setNextKey(previous => previous + 1);
        }}>Add field</Button>
        <Button disabled={busy} onClick={() => setCreating(false)}>Cancel</Button>
        <Button disabled={busy} variant="primary" type="submit">Create form</Button>
      </div>
    </form>}
    {!forms && busy && <p role="status">Loading forms…</p>}
    {forms?.length === 0 && <p>No forms yet.</p>}
    {forms && forms.length > 0 && <ul class="site-forms-list">
      {forms.map(form => <li class="site-forms-panel site-forms-row" key={form.id}>
        <div><h2>{form.title}</h2><p>{form.active ? 'Accepting responses' : 'Closed'} · {form.fields.length} {form.fields.length === 1 ? 'field' : 'fields'}</p></div>
        <div class="site-forms-actions">
          {form.active && <>
            <a href={publicUrl(form.id)} target="_blank" rel="noopener noreferrer">Open form</a>
            <Button onClick={() => void run(async () => {
              const link = publicUrl(form.id);
              try {
                await navigator.clipboard.writeText(link);
                setNotice('Form link copied.');
              } catch {
                setError('To copy the link, open the form and copy its address.');
              }
            })} disabled={busy}>Copy link</Button>
          </>}
          {owner && <Button disabled={busy} onClick={() => loadEntries(form)}>View submissions</Button>}
          {writer && <Button disabled={busy} onClick={() => void run(async () => {
            const active = !form.active;
            await request(`${base}/${encodeURIComponent(form.id)}`, signal, 'PATCH', { active });
            setForms(previous => previous?.map(item => item.id === form.id ? { ...item, active } : item));
            setNotice(active ? 'Form reopened.' : 'Form closed.');
          })}>{form.active ? 'Close form' : 'Reopen form'}</Button>}
        </div>
      </li>)}
    </ul>}
    {selected && <section class="site-forms-panel">
      <h2>{selected.title} submissions</h2>
      {!entries && busy && <p role="status">Loading submissions…</p>}
      {entries?.submissions.length === 0 && <p>No submissions yet.</p>}
      {entries && entries.submissions.length > 0 && <Table caption={`${selected.title} submissions`}>
        <thead><tr><th scope="col">Submitted</th>{selected.fields.map((field, index) => <th scope="col" key={index}>{field.label}</th>)}</tr></thead>
        <tbody>{entries.submissions.map(entry => <tr key={entry.id}>
          <td><time dateTime={new Date(entry.createdAt).toISOString()}>{new Date(entry.createdAt).toLocaleString()}</time></td>
          {entry.answers.map((answer, index) => <td key={index}>{answer}</td>)}
        </tr>)}</tbody>
      </Table>}
      {entries?.nextBefore != null && <Button disabled={busy} onClick={() => loadEntries(selected, entries.nextBefore ?? undefined)}>Load more</Button>}
    </section>}
  </section>;
}
