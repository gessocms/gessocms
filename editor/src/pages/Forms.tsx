import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { mayLeave } from '../ui/unsaved';
import { withApproval } from './approvals';
import { deskChanged } from './desk';
import { FormSettingsPanel } from './FormSettings';
import type { Field } from './formFields';
import { csvUrl, settingsPayload, type FormSettings } from './formsLogic';
import { NewForm } from './NewForm';
import { Submissions } from './Submissions';
import './forms.css';
import { t } from '../words';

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
      if (!signal.aborted) setError(cause instanceof Error ? cause.message : t('pages.Forms.the_request_failed'));
    } finally {
      if (!signal.aborted) setBusy(false);
    }
  }

  useEffect(() => {
    void run(refresh);
    // Who opened the list has seen that there is something new.
    if (owner) void request(`/sites/${encodeURIComponent(siteId)}/messages/seen`, { method: 'POST', signal }).then(deskChanged, () => {});
    return () => controller.abort();
  }, []);

  return <section class="site-forms">
    <header class="site-forms-heading">
      <h1>{t('pages.settingsTabs.forms')}</h1>
      {writer && !creating && <Button variant="primary" disabled={busy || !forms} onClick={() => setCreating(true)}>{t('pages.Forms.new_form')}</Button>}
    </header>
    {error && <p role="alert">{error} {!forms && <Button onClick={() => void run(refresh)}>{t('pages.Forms.retry')}</Button>}</p>}
    {notice && <p role="status">{notice}</p>}
    {writer && creating && <NewForm close={() => setCreating(false)} create={async draft => {
      // A new form is open to the public at once.
      const change = { siteId, kind: 'form.create' as const, change: draft };
      const made = await withApproval('publish', change, headers => request<SiteForm>(base, { signal, method: 'POST', headers, body: draft }));
      if (!made) return;
      setForms(previous => [made.value, ...(previous ?? [])]);
      deskChanged();
      setCreating(false);
      setNotice(t('pages.Forms.form_created'));
    }} />}
    {!forms && busy && <p role="status">{t('pages.Forms.loading_forms')}</p>}
    {writer && !owner && !!forms?.length && <p>{t('pages.Forms.answers_are_for_owners')}</p>}
    {forms?.length === 0 && !creating && <p>{t('pages.Forms.no_forms_yet')}</p>}
    {forms && forms.length > 0 && <ul class="site-forms-list">
      {forms.map(form => <li class="site-forms-panel site-forms-row" key={form.id}>
        <div><h2>{form.title}</h2><p>{form.active ? t('pages.Forms.accepting_responses') : t('pages.Forms.closed')} · {form.fields.length} {form.fields.length === 1 ? t('pages.Forms.field') : t('pages.Forms.fields')}</p></div>
        <div class="site-forms-actions">
          {form.active && <>
            <a href={publicUrl(form.id)} target="_blank" rel="noopener noreferrer">{t('pages.Forms.open_form')}</a>
            <Button onClick={() => void run(async () => {
              const link = publicUrl(form.id);
              try {
                await navigator.clipboard.writeText(link);
                setNotice(t('pages.Forms.form_link_copied'));
              } catch {
                setError(t('pages.Forms.to_copy_the_link_open'));
              }
            })} disabled={busy}>{t('pages.Forms.copy_link')}</Button>
          </>}
          {owner && <Button disabled={busy} onClick={() => setSelected(form)}>{t('pages.Forms.view_submissions')}</Button>}
          {owner && <a class="g-button g-button--secondary" href={csvUrl(form.id)}>{t('pages.Forms.export_csv')}</a>}
          {form.settings && <Button disabled={busy} onClick={() => { if (configure?.id !== form.id && mayLeave()) setConfigure(form); }}>{t('pages.Forms.settings')}</Button>}
          {writer && <Button disabled={busy} onClick={() => void run(async () => {
            const active = !form.active;
            const change = { siteId, kind: active ? 'form.open' as const : 'form.close' as const, targetId: form.id };
            const done = await withApproval('publish', change, headers =>
              request(pathOf(form), { signal, method: 'PATCH', headers, body: { active } }));
            if (!done) return;
            setForms(previous => previous?.map(item => item.id === form.id ? { ...item, active } : item));
            setNotice(active ? t('pages.Forms.form_reopened') : t('pages.Forms.form_closed'));
          })}>{form.active ? t('pages.Forms.close_form') : t('pages.Forms.reopen_form')}</Button>}
          {owner && <Button variant="danger" disabled={busy} onClick={() => setRemoving(form)}>{t('pages.Forms.delete_form')}</Button>}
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
        setNotice(t('pages.Forms.form_settings_saved'));
      }} />}
    {removing && <Dialog title={t('pages.Forms.delete_form')} onDismiss={() => setRemoving(undefined)}>
      <p>{t('pages.Forms.delete_and_every_response_to', { title: removing.title })}</p>
      <div class="confirm-actions">
        <Button onClick={() => setRemoving(undefined)}>{t('pages.Forms.keep_form')}</Button>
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
            setNotice(t('pages.Forms.form_deleted'));
          });
        }}>{t('pages.Forms.delete_form_and_responses')}</Button>
      </div>
    </Dialog>}
    {selected && <Submissions key={selected.id} form={selected} path={pathOf(selected) + '/submissions'} />}
  </section>;
}
