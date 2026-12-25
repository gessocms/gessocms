import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Icon, MORE } from '../collections/Icon';
import { ask } from '../ui/ask';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Menu } from '../ui/Menu';
import { shortDay } from '../ui/time';
import { useUnsaved } from '../ui/unsaved';
import type { PageRef } from './PageAddress';
import { deleteSaved, listSaved, savePage, type Saved } from './savedApi';
import './page-address.css';
import './saved-templates.css';
import { t } from '../words';

/** Resolves to the name when the page is a template now. */
export const saveAsTemplate = (page: PageRef) => ask<string>((answer) => <Save page={page} answer={answer} />);

function Save({ page, answer }: { page: PageRef; answer: (value?: string) => void }) {
  const [name, setName] = useState(page.name);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(name.trim() !== page.name);
  const dismiss = () => {
    if (!busy && mayClose()) answer();
  };
  async function save(event: Event) {
    event.preventDefault();
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      answer((await savePage(page.siteId ?? '', page.id, name)).name);
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }
  return (
    <Dialog title={t('pages.SavedTemplates.save_as_template')} class="address-form" onDismiss={dismiss}>
      <form onSubmit={save}>
        <p>{t('pages.SavedTemplates.a_copy_of_the_draft')}</p>
        <label>
          {t('pages.SavedTemplates.name')}
          <Input autofocus value={name} maxLength={100} disabled={busy} onInput={(event) => setName(event.currentTarget.value)} {...errors.at('name')} />
        </label>
        {errors.note('name')}
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>{t('pages.SavedTemplates.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !name.trim()}>{busy ? t('pages.SavedTemplates.saving') : t('pages.SavedTemplates.save')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

const files = () => {
  const url = './templateFiles.js';
  return (import.meta.env.DEV ? import('./TemplateFiles') : import(/* @vite-ignore */ url)) as Promise<typeof import('./TemplateFiles')>;
};

/** The pages that others can start from, and templates as files. */
export function SavedTemplates({ siteId }: { siteId: string }) {
  const { value: all, error, reload, set } = useLoaded((signal) => listSaved(siteId, signal), [siteId]);
  const [gone, remove] = useState<Saved>();
  const [Files, setFiles] = useState<typeof import('./TemplateFiles')>();
  const [open, show] = useState<'use' | 'make'>();
  const [problem, tell] = useState('');
  useEffect(() => {
    if (open && !Files) files().then((mod) => setFiles(mod), () => { show(undefined); tell(t('pages.SavedTemplates.couldnt_open')); });
  }, [open]);
  const choose = (what: 'use' | 'make') => () => { tell(''); show(what); };
  return (
    <section class="saved-templates" aria-labelledby="saved-templates">
      <header>
        <h2 id="saved-templates">{t('pages.SavedTemplates.templates')}</h2>
        <div class="saved-actions">
          <Button onClick={choose('make')}>{t('pages.SavedTemplates.make_a_file')}</Button>
          <Button onClick={choose('use')}>{t('pages.SavedTemplates.use_a_file')}</Button>
        </div>
      </header>
      <p>{t('pages.SavedTemplates.what_they_are')}</p>
      {problem && <Problem>{problem}</Problem>}
      {error && <LoadError retry={reload}>{t('pages.SavedTemplates.couldnt_load')}</LoadError>}
      {!all && !error && <Skeleton rows label={t('pages.SavedTemplates.loading')} />}
      {!!all?.length && (
        <ul>
          {all.map((one) => (
            <li key={one.id}>
              <span><strong>{one.name}</strong> <small>{t('pages.SavedTemplates.saved_on', { day: shortDay(one.created_at) })}</small></span>
              <Menu class="g-close" aria-label={t('collections.ItemList.more_for', { name: one.name })} label={<Icon path={MORE} size={18} />}>
                <button type="button" class="danger" onClick={() => remove(one)}>{t('pages.SavedTemplates.delete')}</button>
              </Menu>
            </li>
          ))}
        </ul>
      )}
      {gone && <Delete siteId={siteId} template={gone} close={(done) => { remove(undefined); if (done) set(all!.filter((one) => one !== gone)); }} />}
      {open === 'use' && Files && <Files.UseFile siteId={siteId} close={() => show(undefined)} />}
      {open === 'make' && Files && <Files.MakeFile siteId={siteId} close={() => show(undefined)} />}
    </section>
  );
}

function Delete({ siteId, template, close }: { siteId: string; template: Saved; close: (done: boolean) => void }) {
  const [busy, wait] = useState(false);
  const [failed, fail] = useState('');
  async function go() {
    wait(true);
    fail('');
    try {
      await deleteSaved(siteId, template.id);
      close(true);
    } catch (cause) {
      fail(messageOf(cause));
      wait(false);
    }
  }
  return (
    <Dialog title={t('pages.SavedTemplates.delete_template')} class="address-form" onDismiss={() => !busy && close(false)}>
      <p>{t('pages.SavedTemplates.pages_stay', { name: template.name })}</p>
      {failed && <Problem>{failed}</Problem>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={() => close(false)}>{t('pages.SavedTemplates.cancel')}</Button>
        <Button variant="danger" disabled={busy} onClick={go}>{t('pages.SavedTemplates.delete')}</Button>
      </div>
    </Dialog>
  );
}
