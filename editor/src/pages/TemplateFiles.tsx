import { useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { can } from '../state/role';
import { collectionsChanged } from '../collections/changed';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Problem, useLoaded } from '../ui/loaded';
import { follow } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { tabUrl } from './settingsTabs';
import { contentsOf, downloadUrl, lookAt, previewUrl, useFile, type Ask, type Contents, type Left, type Looked, type Note } from './templatesApi';
import './template-files.css';
import { t } from '../words';

/** `a, b and 3 more`. */
function some(names: string[], most = 6): string {
  const more = names.length - most;
  return more > 0 ? t('pages.TemplateFiles.and_more', { names: names.slice(0, most).join(', '), count: more }) : names.join(', ');
}

const LEFT: Record<Left, string> = {
  picture_elsewhere: t('pages.TemplateFiles.left_picture_elsewhere'),
  picture_missing: t('pages.TemplateFiles.left_picture_missing'),
  picture_large: t('pages.TemplateFiles.left_picture_large'),
  file: t('pages.TemplateFiles.left_file'),
  embed: t('pages.TemplateFiles.left_embed'),
  link: t('pages.TemplateFiles.left_link'),
  form: t('pages.TemplateFiles.left_form'),
  part: t('pages.TemplateFiles.left_part'),
  style: t('pages.TemplateFiles.left_style'),
  logo: t('pages.TemplateFiles.left_logo'),
  menu: t('pages.TemplateFiles.left_menu'),
  font: t('pages.TemplateFiles.left_font'),
  extra: t('pages.TemplateFiles.left_extra'),
  entries: t('pages.TemplateFiles.left_entries'),
  addon: t('pages.TemplateFiles.left_addon'),
};

function LeftOut({ notes }: { notes: Note[] }) {
  if (!notes.length) return null;
  const kinds = [...new Set(notes.map((note) => note.left))];
  return (
    <div class="template-left">
      <h3>{t('pages.TemplateFiles.left_out')}</h3>
      <ul>
        {kinds.map((kind) => {
          const names = notes.filter((note) => note.left === kind).map((note) => note.what).filter(Boolean);
          return <li key={kind}>{LEFT[kind]}{names.length > 0 && `: ${some(names)}`}</li>;
        })}
      </ul>
    </div>
  );
}

/** What is in it, one line for each kind of thing there is. */
function Holds({ what }: { what: Contents }) {
  const rows: [string, string][] = [
    [t('pages.TemplateFiles.pages'), some(what.pages.map(({ name }) => name))],
    [t('pages.TemplateFiles.shared_parts'), some(what.parts.map(({ name }) => name))],
    [t('pages.TemplateFiles.content_types'), some(what.collections.map(({ name }) => name))],
    [t('pages.TemplateFiles.entries'), what.entries ? String(what.entries) : ''],
    [t('pages.TemplateFiles.forms'), some(what.forms)],
    [t('pages.TemplateFiles.pictures'), what.pictures ? String(what.pictures) : ''],
  ];
  return (
    <dl class="template-holds">
      {rows.filter(([, text]) => text).map(([name, text]) => <div key={name}><dt>{name}</dt><dd>{text}</dd></div>)}
    </dl>
  );
}

/** Choose a file, look at it, and put it on the site. */
export function UseFile({ siteId, close }: { siteId: string; close: () => void }) {
  const input = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<Looked>();
  const [at, setAt] = useState(0);
  const [look, setLook] = useState(false);
  const [busy, wait] = useState<'reading' | 'adding'>();
  const [added, done] = useState<number>();
  const errors = useFieldErrors();
  const pages = file ? [...file.pages, ...file.parts] : [];

  const run = async (what: 'reading' | 'adding', act: () => Promise<void>) => {
    wait(what);
    errors.clear();
    try {
      await act();
    } catch (cause) {
      errors.fail(cause);
    }
    wait(undefined);
  };
  const read = (chosen?: File) => chosen && void run('reading', async () => {
    setFile(undefined);
    setFile(await lookAt(siteId, chosen));
    setAt(0);
    setLook(false);
  });
  const add = () => run('adding', async () => {
    // Some of it changes what visitors see, which can ask for an approval.
    const made = await withApproval('design', null, (headers) => useFile(siteId, file!.file, look, headers));
    if (!made) return;
    done(made.value.pages.length);
    if (file!.collections.length) collectionsChanged();
  });

  return (
    <Dialog title={t('pages.TemplateFiles.use_a_template_file')} class="template-file" onDismiss={() => busy !== 'adding' && close()}>
      {added !== undefined ? <>
        <p role="status">
          {added ? t('pages.TemplateFiles.added', { count: added }) : t('pages.TemplateFiles.added_nothing_to_open')}
          {look && <> {t('pages.TemplateFiles.the_look_is_online')}</>}
        </p>
        <div class="confirm-actions">
          <Button onClick={close}>{t('pages.TemplateFiles.close')}</Button>
          {added > 0 && <a class="g-button g-button--primary" href={tabUrl('Pages')} onClick={(event) => { close(); follow(event); }}>{t('pages.TemplateFiles.see_the_pages')}</a>}
        </div>
      </> : <>
        <input ref={input} type="file" accept=".zip,application/zip" hidden aria-label={t('pages.TemplateFiles.template_file')}
          onChange={(event) => { read(event.currentTarget.files?.[0]); event.currentTarget.value = ''; }} />
        {!file && <p>{t('pages.TemplateFiles.what_using_does')}</p>}
        {file && <>
          <div class="template-about">
            <strong>{file.template.name}</strong>
            {file.template.author && <span>{t('pages.TemplateFiles.by', { author: file.template.author })}</span>}
            {file.template.licence && <span>{t('pages.TemplateFiles.licence_of', { licence: file.template.licence })}</span>}
            {file.template.about && <p>{file.template.about}</p>}
          </div>
          {pages.length > 0 && <div class="template-look">
            <select class="g-select" aria-label={t('pages.TemplateFiles.page_to_look_at')} value={at} onChange={(event) => setAt(Number(event.currentTarget.value))}>
              {pages.map(({ name, slug }, i) => <option key={i} value={i}>{slug === undefined ? t('pages.TemplateFiles.part_named', { name }) : `${name} · /${slug}`}</option>)}
            </select>
            {/* Nothing runs in it. Its pictures ask who is there, so it has the origin of the editor. */}
            <iframe key={`${at} ${look}`} title={pages[at].name} src={previewUrl(siteId, file.file, at, look)} sandbox="allow-same-origin" />
          </div>}
          <Holds what={file} />
          {file.leads_to.length > 0 && <p class="template-leads">{t('pages.TemplateFiles.links_lead_to', { hosts: file.leads_to.join(', ') })}</p>}
          {file.shows.length > 0 && <p class="template-leads">{t('pages.TemplateFiles.shows_from', { hosts: file.shows.join(', ') })}</p>}
          <LeftOut notes={file.notes} />
          {file.look && can('manageAppearance') && <label class="template-check">
            <input type="checkbox" checked={look} disabled={!!busy} onChange={(event) => setLook(event.currentTarget.checked)} />
            <span>{t('pages.TemplateFiles.take_the_look')}<small>{t('pages.TemplateFiles.the_look_changes_everything')}</small></span>
          </label>}
        </>}
        {errors.rest()}
        <div class="confirm-actions">
          <Button variant={file ? 'secondary' : 'primary'} disabled={!!busy} onClick={() => input.current?.click()}>
            {busy === 'reading' ? t('pages.TemplateFiles.reading') : file ? t('pages.TemplateFiles.choose_another') : t('pages.TemplateFiles.choose_a_file')}
          </Button>
          {file && <Button variant="primary" disabled={!!busy} onClick={() => void add()}>{busy === 'adding' ? t('pages.TemplateFiles.adding') : t('pages.TemplateFiles.add_to_the_site')}</Button>}
        </div>
      </>}
    </Dialog>
  );
}

const NOTHING: Ask = { name: '', about: '', author: '', licence: '', pages: [], look: true, entries: false };
type Row = { id: string; title: string; slug: string };

/** More pages than this get a search. */
const FEW = 12;

async function allPages(siteId: string, signal: AbortSignal): Promise<Row[]> {
  const all: Row[] = [];
  for (let after = ''; ;) {
    const query = new URLSearchParams({ limit: '200', ...(after && { after }) });
    const got = await request<{ pages: Row[]; next_after?: string | null }>(`/sites/${encodeURIComponent(siteId)}/pages?${query}`, { signal });
    all.push(...got.pages);
    if (!got.next_after) return all;
    after = got.next_after;
  }
}

const megabytes = (bytes: number) => new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(Math.max(0.1, bytes / 1024 / 1024));

/** Put pages into a file for another site. What is in it, and what is not, is said before the download. */
export function MakeFile({ siteId, close }: { siteId: string; close: () => void }) {
  const [ask, set] = useState(NOTHING);
  const [all, takeAll] = useState(true);
  const [ready, show] = useState<Contents>();
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const [wish, find] = useState('');
  const { value: pages, error } = useLoaded(async (signal) => (all ? undefined : allPages(siteId, signal)), [siteId, all]);
  const found = pages?.filter(({ title, slug }) => `${title} /${slug}`.toLocaleLowerCase().includes(wish.trim().toLocaleLowerCase())) ?? [];
  const { mayClose, done } = useUnsaved(!!ask.name.trim() && !ready);
  const wanted = { ...ask, pages: all ? [] : ask.pages };
  const dismiss = () => { if (mayClose()) close(); };
  const change = (next: Partial<Ask>) => { errors.clear(); set({ ...ask, ...next }); };
  const text = (key: 'name' | 'about' | 'author' | 'licence', label: string, max: number, help?: string) => (
    <label class="template-field">
      {label}
      <Input value={ask[key]} maxLength={max} required={key === 'name'} disabled={busy} onInput={(event) => change({ [key]: event.currentTarget.value })} {...errors.at(key, help && 'template-' + key)} />
      {errors.note(key)}
      {help && <small id={'template-' + key}>{help}</small>}
    </label>
  );
  async function look(event: Event) {
    event.preventDefault();
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      show(await contentsOf(siteId, wanted));
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  }
  return (
    <Dialog title={t('pages.TemplateFiles.make_a_template_file')} class="template-file" onDismiss={dismiss}>
      {ready ? <>
        <p>{t('pages.TemplateFiles.this_is_in_it', { size: megabytes(ready.size) })}</p>
        <Holds what={ready} />
        <LeftOut notes={ready.notes} />
        <p>{t('pages.TemplateFiles.whoever_has_it')}</p>
        <div class="confirm-actions">
          <Button onClick={() => show(undefined)}>{t('pages.TemplateFiles.back')}</Button>
          <a class="g-button g-button--primary" href={downloadUrl(siteId, wanted)} download onClick={() => { done(); setTimeout(close); }}>{t('pages.TemplateFiles.download')}</a>
        </div>
      </> : <form onSubmit={look}>
        <p>{t('pages.TemplateFiles.what_making_does')}</p>
        {text('name', t('pages.TemplateFiles.name'), 100)}
        {text('about', t('pages.TemplateFiles.about'), 300)}
        <div class="template-pair">
          {text('author', t('pages.TemplateFiles.author'), 100)}
          {text('licence', t('pages.TemplateFiles.licence'), 60, t('pages.TemplateFiles.licence_help'))}
        </div>
        <fieldset disabled={busy}>
          <legend>{t('pages.TemplateFiles.which_pages')}</legend>
          <label class="template-check"><input type="radio" name="which" checked={all} onChange={() => takeAll(true)} /><span>{t('pages.TemplateFiles.all_pages')}</span></label>
          <label class="template-check"><input type="radio" name="which" checked={!all} onChange={() => takeAll(false)} /><span>{t('pages.TemplateFiles.only_these')}</span></label>
          {!all && (error ? <Problem>{t('pages.TemplateFiles.couldnt_load_the_pages')}</Problem> : <div class="template-pages">
            {(pages?.length ?? 0) > FEW && <Input type="search" aria-label={t('pages.Library.search_pages')} placeholder={t('pages.Library.search_pages')} value={wish}
              onInput={(event) => find(event.currentTarget.value)} onKeyDown={(event) => event.key === 'Enter' && event.preventDefault()} />}
            {pages && !found.length && <p role="status">{t('pages.TemplateFiles.no_page_like_this')}</p>}
            {found.map(({ id, title, slug }) => (
              <label class="template-check" key={id}>
                <input type="checkbox" checked={ask.pages.includes(id)} onChange={(event) => change({ pages: event.currentTarget.checked ? [...ask.pages, id] : ask.pages.filter((one) => one !== id) })} />
                <span>{title} <small>/{slug}</small></span>
              </label>
            ))}
          </div>)}
        </fieldset>
        <label class="template-check"><input type="checkbox" checked={ask.look} disabled={busy} onChange={(event) => change({ look: event.currentTarget.checked })} /><span>{t('pages.TemplateFiles.with_the_look')}</span></label>
        <label class="template-check"><input type="checkbox" checked={ask.entries} disabled={busy} onChange={(event) => change({ entries: event.currentTarget.checked })} /><span>{t('pages.TemplateFiles.with_entries')}</span></label>
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>{t('pages.TemplateFiles.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !ask.name.trim() || (!all && !ask.pages.length)}>{busy ? t('pages.TemplateFiles.one_moment') : t('pages.TemplateFiles.continue')}</Button>
        </div>
      </form>}
    </Dialog>
  );
}
