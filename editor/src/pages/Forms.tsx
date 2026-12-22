import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { can } from '../state/role';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { withApproval } from './approvals';
import { FormSettingsPanel } from './FormSettings';
import {
  csvUrl, fieldPayload, KIND_OPTIONS, MAX_FIELDS, parseOptions, settingsPayload,
  type Field, type FormSettings, type Kind,
} from './formsLogic';
import { Submissions } from './Submissions';
import './forms.css';

interface DraftField extends Field { key: number; optionsText: string }
/** `settings` are for owners. Everyone else gets null. */
export interface SiteForm { id: string; title: string; fields: Field[]; active: boolean; settings: FormSettings | null }

const initialField = (): DraftField => ({ key: 0, label: '', kind: 'text', required: true, optionsText: '' });
const publicUrl = (id: string) => new URL('/forms/' + encodeURIComponent(id), location.origin).href;

export function Forms({ siteId, writer }: { siteId: string; writer: boolean }) {
  return <SiteForms key={siteId} siteId={siteId} writer={writer} />;
}

function SiteForms({ siteId, writer }: { siteId: string; writer: boolean }) {
  const [forms, setForms] = useState<SiteForm[]>();
  const [title, setTitle] = useState('');
  const [fields, setFields] = useState([initialField()]);
  const [nextKey, setNextKey] = useState(1);
  const [creating, setCreating] = useState(false);
  const [selected, setSelected] = useState<SiteForm>();
  const [removing, setRemoving] = useState<SiteForm>();
  const [configure, setConfigure] = useState<SiteForm>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [controller] = useState(() => new AbortController());
  const signal = controller.signal;
  const owner = can('manageSettings');
  const base = '/sites/' + encodeURIComponent(siteId) + '/forms';
  const pathOf = (form: SiteForm) => base + '/' + encodeURIComponent(form.id);

  async function refresh() {
    setForms((await request<{ forms: SiteForm[] }>(base, { signal })).forms);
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
    return () => controller.abort();
  }, []);

  function updateField(key: number, change: Partial<DraftField>) {
    setFields(previous => previous.map(field => field.key === key ? { ...field, ...change } : field));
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
        const body = {
          title,
          fields: fields.map(field => fieldPayload({
            label: field.label, kind: field.kind, required: field.required,
            options: parseOptions(field.optionsText),
          })),
        };
        const made = await withApproval('publish', { siteId, kind: 'form.create', change: body }, headers =>
          request<SiteForm>(base, { signal, method: 'POST', headers, body }));
        if (!made) return;
        setForms(previous => [made.value, ...(previous ?? [])]);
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
          {owner && <Button disabled={busy} onClick={() => setSelected(form)}>View submissions</Button>}
          {owner && <a class="g-button g-button--secondary" href={csvUrl(form.id)}>Export CSV</a>}
          {form.settings && <Button disabled={busy} onClick={() => setConfigure(form)}>Settings</Button>}
          {writer && <Button disabled={busy} onClick={() => void run(async () => {
            const active = !form.active;
            const change = { siteId, kind: active ? 'form.open' as const : 'form.close' as const, targetId: form.id };
            const done = await withApproval('publish', change, headers =>
              request(pathOf(form), { signal, method: 'PATCH', headers, body: { active } }));
            if (!done) return;
            setForms(previous => previous?.map(item => item.id === form.id ? { ...item, active } : item));
            setNotice(active ? 'Form reopened.' : 'Form closed.');
          })}>{form.active ? 'Close form' : 'Reopen form'}</Button>}
          {owner && <Button variant="danger" disabled={busy} onClick={() => setRemoving(form)}>Delete form</Button>}
        </div>
      </li>)}
    </ul>}
    {configure?.settings && <FormSettingsPanel key={configure.id} title={configure.title} saved={configure.settings} busy={busy}
      cancel={() => setConfigure(undefined)}
      save={draft => void run(async () => {
        const done = await withApproval('manageSettings', null, headers =>
          request(pathOf(configure), { signal, method: 'PATCH', headers, body: { settings: settingsPayload(draft) } }));
        if (!done) return;
        await refresh();
        setConfigure(undefined);
        setNotice('Form settings saved.');
      })} />}
    {removing && <Dialog title="Delete form" onDismiss={() => setRemoving(undefined)}>
      <p>Delete “{removing.title}” and every response to it? The public address stops working. This cannot be undone.</p>
      <div class="confirm-actions">
        <Button onClick={() => setRemoving(undefined)}>Keep form</Button>
        <Button variant="danger" onClick={() => {
          const gone = removing;
          setRemoving(undefined);
          void run(async () => {
            const done = await withApproval('manageSettings', null, headers =>
              request(pathOf(gone), { signal, method: 'DELETE', headers }));
            if (!done) return;
            setForms(previous => previous?.filter(item => item.id !== gone.id));
            setSelected(current => current?.id === gone.id ? undefined : current);
            setConfigure(current => current?.id === gone.id ? undefined : current);
            setNotice('Form deleted.');
          });
        }}>Delete form and responses</Button>
      </div>
    </Dialog>}
    {selected && <Submissions key={selected.id} form={selected} path={pathOf(selected) + '/submissions'} />}
  </section>;
}
