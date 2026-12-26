import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { Icon, MORE } from '../collections/Icon';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Menu } from '../ui/Menu';
import { announce } from '../ui/notice';
import { follow, go, useSearch } from '../ui/route';
import { Screen } from '../ui/Screen';
import { mayLeave } from '../ui/unsaved';
import { withApproval } from './approvals';
import { deskChanged } from './deskChanged';
import { FormSettingsPanel } from './FormSettings';
import type { Field } from './formFields';
import { csvUrl, settingsPayload, type FormSettings } from './formsLogic';
import { MessageList } from './Messages';
import { NewForm } from './NewForm';
import { tabUrl } from './settingsTabs';
import './forms.css';
import { t } from '../words';

/** `settings` are for owners. Everyone else gets null. */
export interface SiteForm { id: string; title: string; fields: Field[]; active: boolean; settings: FormSettings | null }

const publicUrl = (id: string) => new URL('/forms/' + encodeURIComponent(id), location.origin).href;
const messagesOf = (id: string) => tabUrl('Forms') + '&form=' + encodeURIComponent(id);

/** What visitors sent, and under it the forms they sent it with. */
export function Forms({ siteId, writer }: { siteId: string; writer: boolean }) {
  const base = '/sites/' + encodeURIComponent(siteId) + '/forms';
  const pathOf = (form: SiteForm) => base + '/' + encodeURIComponent(form.id);
  const { value: forms, error: failed, reload, set } = useLoaded((signal) => request<{ forms: SiteForm[] }>(base, { signal }).then((found) => found.forms), [base]);
  const only = new URLSearchParams(useSearch()).get('form');
  const [creating, create] = useState(false);
  const [configure, setConfigure] = useState<SiteForm>();
  const [removing, setRemoving] = useState<{ form: SiteForm; messages?: boolean }>();
  // Another number reads the messages again.
  const [round, again] = useState(0);
  const [error, setError] = useState('');
  const owner = can('manageSettings');
  const reads = can('messages');
  // An address of one form ends what was open here.
  useEffect(() => {
    create(false);
    setConfigure(undefined);
  }, [only]);

  async function run(action: () => Promise<unknown>) {
    setError('');
    try {
      await action();
    } catch (cause) {
      setError(messageOf(cause));
    }
  }
  const copy = async (form: SiteForm) => {
    try {
      await navigator.clipboard.writeText(publicUrl(form.id));
      announce(t('pages.Forms.form_link_copied'));
    } catch {
      setError(t('pages.Forms.to_copy_the_link_open'));
    }
  };
  const open = (form: SiteForm) => run(async () => {
    const active = !form.active;
    const change = { siteId, kind: active ? 'form.open' as const : 'form.close' as const, targetId: form.id };
    const done = await withApproval('publish', change, (headers) => request(pathOf(form), { method: 'PATCH', headers, body: { active } }));
    if (!done) return;
    set(forms!.map((item) => (item.id === form.id ? { ...item, active } : item)));
    announce(active ? t('pages.Forms.form_reopened') : t('pages.Forms.form_closed'));
  });
  const remove = (form: SiteForm) => run(async () => {
    const done = await withApproval('manageSettings', null, (headers) => request(pathOf(form), { method: 'DELETE', headers }));
    if (!done) return;
    set(forms!.filter((item) => item.id !== form.id));
    deskChanged();
    announce(t('pages.Forms.form_deleted'));
    if (only === form.id) go(tabUrl('Forms'));
  });

  const empty = (form: SiteForm) => run(async () => {
    await request(pathOf(form) + '/submissions/delete', { method: 'POST', body: { all: true } });
    deskChanged();
    again((n) => n + 1);
    announce(t('pages.Forms.messages_deleted'));
  });

  const toAll = { label: t('pages.settingsTabs.forms'), href: tabUrl('Forms'), onClick: follow };
  if (creating) return (
    <Screen form title={t('pages.NewForm.new_form')} back={{ label: t('pages.settingsTabs.forms'), onClick: () => mayLeave() && create(false) }}>
      <NewForm close={() => create(false)} create={async (draft) => {
        // A new form is open to the public at once.
        const change = { siteId, kind: 'form.create' as const, change: draft };
        const made = await withApproval('publish', change, (headers) => request<SiteForm>(base, { method: 'POST', headers, body: draft }));
        if (!made) return;
        set([made.value, ...(forms ?? [])]);
        deskChanged();
        create(false);
        announce({ text: t('pages.Forms.form_created'), link: { label: t('pages.Forms.open_form'), href: publicUrl(made.value.id) } });
      }} />
    </Screen>
  );
  if (configure?.settings) return (
    <Screen form title={t('pages.FormSettings.settings', { title: configure.title })} back={{ label: t('pages.settingsTabs.forms'), onClick: () => mayLeave() && setConfigure(undefined) }}>
      <FormSettingsPanel saved={configure.settings} close={() => setConfigure(undefined)} save={async (draft) => {
        const done = await withApproval('manageSettings', null, (headers) =>
          request(pathOf(configure), { method: 'PATCH', headers, body: { settings: settingsPayload(draft) } }));
        if (!done) return;
        reload();
        setConfigure(undefined);
        announce(t('pages.Forms.form_settings_saved'));
      }} />
    </Screen>
  );

  /** Everything beyond reading. The one that destroys stands apart and asks first. */
  const more = (form: SiteForm) => (
    <Menu variant="ghost" class="g-close" aria-label={t('collections.ItemList.more_for', { name: form.title })} label={<Icon path={MORE} size={18} />}>
      {form.active && <a href={publicUrl(form.id)} target="_blank" rel="noopener noreferrer">{t('pages.Forms.open_form')}</a>}
      {form.active && <button type="button" onClick={() => void copy(form)}>{t('pages.Forms.copy_link')}</button>}
      {reads && <a href={csvUrl(form.id)} download>{t('pages.Forms.export_csv')}</a>}
      {form.settings && <button type="button" onClick={() => setConfigure(form)}>{t('pages.Forms.settings')}</button>}
      {writer && <button type="button" onClick={() => void open(form)}>{form.active ? t('pages.Forms.close_form') : t('pages.Forms.reopen_form')}</button>}
      {reads && <>
        <hr />
        <button type="button" class="danger" onClick={() => setRemoving({ form, messages: true })}>{t('pages.Forms.delete_messages')}</button>
        {owner && <button type="button" class="danger" onClick={() => setRemoving({ form })}>{t('pages.Forms.delete_form')}</button>}
      </>}
    </Menu>
  );
  const question = removing && (
    <Dialog title={removing.messages ? t('pages.Forms.delete_messages') : t('pages.Forms.delete_form')} onDismiss={() => setRemoving(undefined)}>
      <p>{removing.messages ? t('pages.Forms.every_message_goes', { title: removing.form.title }) : t('pages.Forms.delete_and_every_response_to', { title: removing.form.title })}</p>
      <div class="confirm-actions">
        <Button onClick={() => setRemoving(undefined)}>{t('pages.Messages.keep')}</Button>
        <Button variant="danger" onClick={() => {
          setRemoving(undefined);
          void (removing.messages ? empty(removing.form) : remove(removing.form));
        }}>{t('pages.Messages.delete')}</Button>
      </div>
    </Dialog>
  );
  const problem = error && <Problem>{error}</Problem>;

  const one = only ? forms?.find((form) => form.id === only) : undefined;
  if (only && reads && (one || !forms)) return (
    <Screen title={one?.title ?? ''} back={toAll} actions={one && more(one)}>
      {problem}
      {question}
      {one && <MessageList key={one.id + round} siteId={siteId} forms={forms!} only={one.id} />}
    </Screen>
  );
  const add = (variant: 'primary' | 'secondary') => <Button variant={variant} disabled={!forms} onClick={() => create(true)}>{t('pages.Forms.new_form')}</Button>;
  return (
    <Screen actions={writer && !!forms?.length && add('secondary')}>
      {problem}
      {question}
      {failed ? <LoadError retry={reload}>{t('pages.Forms.not_loaded')}</LoadError>
        : !forms ? <Skeleton rows label={t('pages.Forms.loading_forms')} />
        : !forms.length ? <Empty title={t('pages.Forms.no_forms_yet')} action={writer && add('primary')}>{t('pages.Forms.what_a_form_does')}</Empty>
        : <>
          {reads ? <MessageList key={round} siteId={siteId} forms={forms} /> : <p>{t('pages.Forms.answers_are_for_owners')}</p>}
          <section class="site-forms" aria-labelledby="site-forms">
            <h2 id="site-forms">{t('pages.Forms.forms')}</h2>
            <ul class="rows">
              {forms.map((form) => (
                <li class="site-forms-row" key={form.id}>
                  <div>
                    <strong>{form.title}</strong>
                    <p>{form.active ? t('pages.Forms.accepting_responses') : t('pages.Forms.closed')} · {form.fields.length} {form.fields.length === 1 ? t('pages.Forms.field') : t('pages.Forms.fields')}</p>
                  </div>
                  {reads && <a class="g-button" href={messagesOf(form.id)} onClick={follow}>{t('pages.Forms.read')}</a>}
                  {more(form)}
                </li>
              ))}
            </ul>
          </section>
        </>}
    </Screen>
  );
}
