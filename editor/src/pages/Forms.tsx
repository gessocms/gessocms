import { useEffect, useState } from 'preact/hooks';
import { fetchStatus } from '../auth/api';
import { Button, Input, Select, Table } from '../ui/controls';
import { headers } from './api';
import {
  csvUrl, defaultSettings, fieldPayload, KIND_OPTIONS, MAX_FIELDS, parseOptions,
  type Field, type FormSettings, type Kind,
} from './formsLogic';

interface DraftField extends Field { key: number; optionsText: string }
interface SiteForm { id: string; title: string; fields: Field[]; active: boolean; settings: FormSettings }
interface Submission { id: number; createdAt: number; answers: string[] }
interface Submissions { submissions: Submission[]; nextBefore: number | null }

const initialField = (): DraftField => ({ key: 0, label: '', kind: 'text', required: true, optionsText: '' });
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
  const [fields, setFields] = useState([initialField()]);
  const [nextKey, setNextKey] = useState(1);
  const [creating, setCreating] = useState(false);
  const [selected, setSelected] = useState<SiteForm>();
  const [entries, setEntries] = useState<Submissions>();
  const [configure, setConfigure] = useState<SiteForm>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [controller] = useState(() => new AbortController());
  const signal = controller.signal;
  const base = '/api/editor/sites/' + encodeURIComponent(siteId) + '/forms';

  async function refresh() {
    const data = await request<{ forms: SiteForm[] }>(base, signal);
    setForms(data.forms.map(form => ({ ...form, settings: { ...defaultSettings(), ...form.settings } })));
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

  function updateField(key: number, change: Partial<DraftField>) {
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
          title,
          fields: fields.map(field => fieldPayload({
            label: field.label, kind: field.kind, required: field.required,
            options: parseOptions(field.optionsText),
          })),
        });
        setForms(previous => [{ ...form, settings: { ...defaultSettings(), ...form.settings } }, ...(previous ?? [])]);
        setTitle('');
        setFields([initialField()]);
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
            {KIND_OPTIONS.map(option => <option key={option.value} value={option.value}>{option.label}</option>)}
          </Select></label>
          {field.kind === 'select' && <label class="site-forms-options">Options <textarea rows={3} required maxLength={2400} value={field.optionsText}
            onInput={event => updateField(field.key, { optionsText: event.currentTarget.value })} placeholder="One option per line" /></label>}
          <label class="site-forms-checkbox"><input type="checkbox" checked={field.required} onChange={event => updateField(field.key, { required: event.currentTarget.checked })} /> Required</label>
          <Button disabled={fields.length === 1} aria-label={`Remove field ${index + 1}`}
            onClick={() => setFields(previous => previous.filter(item => item.key !== field.key))}>Remove</Button>
        </fieldset>)}
      </div>
      <div class="site-forms-actions">
        <Button disabled={fields.length >= MAX_FIELDS} onClick={() => {
          setFields(previous => [...previous, { ...initialField(), key: nextKey }]);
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
          {owner && <a class="g-button g-button--secondary" href={csvUrl(form.id)}>Export CSV</a>}
          {writer && <Button disabled={busy} onClick={() => setConfigure(form)}>Settings</Button>}
          {writer && <Button disabled={busy} onClick={() => void run(async () => {
            const active = !form.active;
            await request(`${base}/${encodeURIComponent(form.id)}`, signal, 'PATCH', { active });
            setForms(previous => previous?.map(item => item.id === form.id ? { ...item, active } : item));
            setNotice(active ? 'Form reopened.' : 'Form closed.');
          })}>{form.active ? 'Close form' : 'Reopen form'}</Button>}
        </div>
      </li>)}
    </ul>}
    {configure && writer && <FormSettingsPanel form={configure} busy={busy} onCancel={() => setConfigure(undefined)}
      onSave={(settings) => void run(async () => {
        await request(`${base}/${encodeURIComponent(configure.id)}`, signal, 'PATCH', { settings });
        setForms(previous => previous?.map(item => item.id === configure.id ? { ...item, settings: { ...item.settings, ...settings, turnstileConfigured: !!(settings.turnstileSecret || item.settings.turnstileConfigured), resendConfigured: !!(settings.resendApiKey || item.settings.resendConfigured), smtpConfigured: !!(settings.smtpPassword || item.settings.smtpConfigured) } } : item));
        setConfigure(undefined);
        setNotice('Form settings saved.');
      })} />}
    {selected && <section class="site-forms-panel">
      <h2>{selected.title} submissions</h2>
      <div class="site-forms-actions">
        {owner && <a class="g-button g-button--secondary" href={csvUrl(selected.id)}>Export CSV</a>}
      </div>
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

function FormSettingsPanel({ form, busy, onSave, onCancel }: {
  form: SiteForm; busy: boolean;
  onSave: (settings: Record<string, unknown>) => void;
  onCancel: () => void;
}) {
  const current = form.settings;
  const [origins, setOrigins] = useState(current.allowedOrigins.join('\n'));
  const [cap, setCap] = useState(String(current.maxSubmissions));
  const [siteKey, setSiteKey] = useState(current.turnstileSiteKey);
  const [secret, setSecret] = useState('');
  const [notifyEmail, setNotifyEmail] = useState(current.notifyEmail);
  const [notifyFrom, setNotifyFrom] = useState(current.notifyFrom);
  const [resendKey, setResendKey] = useState('');
  const [smtpHost, setSmtpHost] = useState(current.smtpHost);
  const [smtpPort, setSmtpPort] = useState(current.smtpPort ? String(current.smtpPort) : '');
  const [smtpUser, setSmtpUser] = useState(current.smtpUsername);
  const [smtpPassword, setSmtpPassword] = useState('');
  return <form class="site-forms-panel" onSubmit={event => {
    event.preventDefault();
    const settings: Record<string, unknown> = {
      allowedOrigins: parseOptions(origins),
      maxSubmissions: Number(cap) || 100000,
      turnstileSiteKey: siteKey,
      notifyEmail, notifyFrom, smtpHost, smtpUsername: smtpUser,
    };
    if (secret) settings.turnstileSecret = secret;
    if (resendKey) settings.resendApiKey = resendKey;
    if (smtpPassword) settings.smtpPassword = smtpPassword;
    if (smtpPort) settings.smtpPort = Number(smtpPort);
    onSave(settings);
  }}>
    <h2>{form.title} settings</h2>
    <label>Allowed origins <textarea rows={3} value={origins} onInput={event => setOrigins(event.currentTarget.value)}
      placeholder="https://www.example.com — one per line. The hosted form origin is always allowed." /></label>
    <label>Maximum submissions <Input type="number" min={1} max={1000000} value={cap} onInput={event => setCap(event.currentTarget.value)} /></label>
    <label>Turnstile site key <Input value={siteKey} maxLength={120} onInput={event => setSiteKey(event.currentTarget.value)} autocomplete="off" /></label>
    <label>Turnstile secret {current.turnstileConfigured ? '(saved)' : ''} <Input type="password" value={secret} maxLength={256}
      onInput={event => setSecret(event.currentTarget.value)} autocomplete="new-password" /></label>
    <label>Notify email <Input type="email" value={notifyEmail} onInput={event => setNotifyEmail(event.currentTarget.value)} /></label>
    <label>From address <Input type="email" value={notifyFrom} onInput={event => setNotifyFrom(event.currentTarget.value)} /></label>
    <label>Resend API key {current.resendConfigured ? '(saved)' : ''} <Input type="password" value={resendKey} maxLength={256}
      onInput={event => setResendKey(event.currentTarget.value)} autocomplete="new-password" /></label>
    <label>SMTP host <Input value={smtpHost} onInput={event => setSmtpHost(event.currentTarget.value)} /></label>
    <label>SMTP port <Input type="number" min={1} max={65535} value={smtpPort} onInput={event => setSmtpPort(event.currentTarget.value)} /></label>
    <label>SMTP username <Input value={smtpUser} onInput={event => setSmtpUser(event.currentTarget.value)} /></label>
    <label>SMTP password {current.smtpConfigured ? '(saved)' : ''} <Input type="password" value={smtpPassword} maxLength={256}
      onInput={event => setSmtpPassword(event.currentTarget.value)} autocomplete="new-password" /></label>
    <div class="site-forms-actions">
      <Button disabled={busy} onClick={onCancel}>Cancel</Button>
      <Button disabled={busy} variant="primary" type="submit">Save settings</Button>
    </div>
  </form>;
}
