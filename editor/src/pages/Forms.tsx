import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { mayLeave } from '../ui/unsaved';
import { withApproval } from './approvals';
import { FormSettingsPanel } from './FormSettings';
import type { Field } from './formFields';
import { csvUrl, settingsPayload, type FormSettings } from './formsLogic';
import { NewForm } from './NewForm';
import { Submissions } from './Submissions';
import './forms.css';

/** `settings` are for owners. Everyone else gets null. */
export interface SiteForm { id: string; title: string; fields: Field[]; active: boolean; settings: FormSettings | null }

const publicUrl = (id: string) => new URL('/forms/' + encodeURIComponent(id), location.origin).href;

export function Forms({ siteId, writer }: { siteId: string; writer: boolean }) {
  return <SiteForms key={siteId} siteId={siteId} writer={writer} />;
}

function SiteForms({ siteId, writer }: { siteId: string; writer: boolean }) {
  const [forms, setForms] = useState<SiteForm[]>();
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

  return <section class="site-forms">
    <header class="site-forms-heading">
      <h1>Forms</h1>
      {writer && !creating && <Button variant="primary" disabled={busy || !forms} onClick={() => setCreating(true)}>New form</Button>}
    </header>
    {error && <p role="alert">{error} {!forms && <Button onClick={() => void run(refresh)}>Retry</Button>}</p>}
    {notice && <p role="status">{notice}</p>}
    {writer && creating && <NewForm close={() => setCreating(false)} create={async draft => {
      // A new form is open to the public at once.
      const change = { siteId, kind: 'form.create' as const, change: draft };
      const made = await withApproval('publish', change, headers => request<SiteForm>(base, { signal, method: 'POST', headers, body: draft }));
      if (!made) return;
      setForms(previous => [made.value, ...(previous ?? [])]);
      setCreating(false);
      setNotice('Form created.');
    }} />}
    {!forms && busy && <p role="status">Loading forms…</p>}
    {forms?.length === 0 && !creating && <p>No forms yet.</p>}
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
          {form.settings && <Button disabled={busy} onClick={() => { if (configure?.id !== form.id && mayLeave()) setConfigure(form); }}>Settings</Button>}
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
    {configure?.settings && <FormSettingsPanel key={configure.id} title={configure.title} saved={configure.settings}
      close={() => setConfigure(undefined)}
      save={async draft => {
        const done = await withApproval('manageSettings', null, headers =>
          request(pathOf(configure), { signal, method: 'PATCH', headers, body: { settings: settingsPayload(draft) } }));
        if (!done) return;
        await refresh();
        setConfigure(undefined);
        setNotice('Form settings saved.');
      }} />}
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
