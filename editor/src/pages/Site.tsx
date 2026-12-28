import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import { HERE, zoneName, zones, zoneText } from '../collections/zones';
import { DaysQuestion, unclearIn, type MidnightDates, type Unclear } from '../publish/DaysQuestion';
import { knowZone } from '../publish/siteZone';
import { can } from '../state/role';
import { Button, Input, Select } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { follow, stay } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { addressDoubt, deployLine, readSite, readStatus, rebuild, saveSite, type Site as SiteRow, type Status } from './liveApi';
import { deskChanged } from './deskChanged';
import { EditorAddress } from './EditorAddress';
import { languageName, SITE_LANGUAGES as LANGUAGES } from './siteLanguages';
import { LoadError, Problem, useScreen } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { HostPart } from './hostParts';
import { t } from '../words';

/** Pages that would count as pages in another language, because they are in its folder. */
interface Turning {
  language: string;
  count: number;
  title: string;
  path: string;
}

/** What the server asks before it changes the languages, if that is why it refused. */
function turningIn(cause: unknown): Turning | undefined {
  if (!(cause instanceof RequestError) || cause.code !== 'pages_change_language') return;
  const { language, count, pages } = cause.body as { language: string; count: number; pages: { title: string; path: string }[] };
  return { language, count, title: pages[0]?.title ?? '', path: pages[0]?.path ?? '' };
}

function TurningQuestion({ about: { language, count, title, path }, busy, yes, no }: { about: Turning; busy: boolean; yes: () => void; no: () => void }) {
  return <div class="zone-days" role="status">
    <p>{t('pages.Site.pages_change_language', { count, title, path: <code>{path}</code>, language })}</p>
    <div>
      <Button variant="primary" disabled={busy} onClick={yes}>{t('pages.Site.that_is_right')}</Button>
      <Button disabled={busy} onClick={no}>{t('pages.Site.leave_the_languages')}</Button>
    </div>
  </div>;
}

function General({ site, saved }: { site: SiteRow; saved: (site: SiteRow) => void }) {
  const [name, setName] = useState(site.name);
  const [url, setUrl] = useState(site.publicUrl ?? '');
  const [lang, setLang] = useState(site.lang);
  const [search, setSearch] = useState(site.search);
  const [zone, setZone] = useState(site.timeZone ?? '');
  const [unclear, ask] = useState<Unclear>();
  const [turning, turn] = useState<Turning>();
  /** What was answered already. A change can bring more than one question. */
  const [answers, answer] = useState<{ midnightDates?: MidnightDates; pagesChangeLanguage?: true }>({});
  const [other, custom] = useState(false);
  const [busy, wait] = useState(false);
  const [notice, note] = useState('');
  const [doubted, doubt] = useState('');
  const errors = useFieldErrors();
  useEffect(() => setUrl(site.publicUrl ?? ''), [site.publicUrl]);
  const change = {
    ...(name.trim() !== site.name && { name: name.trim() }),
    ...(url.trim() !== (site.publicUrl ?? '') && { publicUrl: url.trim() }),
    ...(lang.trim() !== site.lang && { lang: lang.trim() }),
    ...(search !== site.search && { search }),
    ...(zone !== (site.timeZone ?? '') && { timeZone: zone }),
  };
  const changed = Object.keys(change).length > 0;
  useUnsaved(changed);
  const edit = (set: (value: string) => void) => (e: { currentTarget: { value: string } }) => {
    note('');
    ask(undefined);
    turn(undefined);
    answer({});
    errors.clear();
    set(e.currentTarget.value);
  };
  async function submit(answered: typeof answers = {}) {
    if (busy) return;
    const question = change.publicUrl && change.publicUrl !== doubted ? addressDoubt(change.publicUrl) : '';
    if (question) {
      doubt(change.publicUrl!);
      errors.fail(fieldProblem('publicUrl', question));
      return;
    }
    wait(true);
    errors.clear();
    try {
      const next = await saveSite(site.id, { ...change, ...answered });
      if (!next) return;
      setName(next.name);
      setUrl(next.publicUrl ?? '');
      setLang(next.lang);
      setSearch(next.search);
      setZone(next.timeZone ?? '');
      knowZone(next.timeZone);
      custom(false);
      ask(undefined);
      turn(undefined);
      answer({});
      saved(next);
      note(t('pages.Site.settings_saved'));
    } catch (cause) {
      const turns = turningIn(cause);
      const question = unclearIn(cause, zone);
      answer(answered);
      ask(question);
      turn(turns);
      if (!question && !turns) errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  const preset = !site.publicUrl && site.effectiveUrl;
  const choices = LANGUAGES.includes(lang) || other ? LANGUAGES : [lang, ...LANGUAGES];
  return <form class="settings-card" onSubmit={e => { e.preventDefault(); void submit(); }}>
    <h2>{t('pages.Site.general')}</h2>
    <label>{t('pages.Site.site_name')}
      <Input class="plain" required maxLength={120} value={name} disabled={busy} onInput={edit(setName)} {...errors.at('name')} />
      {errors.note('name')}
    </label>
    <label>{t('pages.Site.public_address')}
      <Input type="text" inputMode="url" autocomplete="url" value={url} disabled={busy} onInput={edit(setUrl)}
        placeholder={preset || 'https://www.example.com'} {...errors.at('publicUrl', 'address-help')} />
      {errors.note('publicUrl')}
      <small id="address-help">{preset
        ? t('pages.Site.set_by_the_server_enter', { preset })
        : t('pages.Site.where_visitors_find_this_site')}</small>
    </label>
    <label>{t('pages.Site.language')}
      <Select value={other ? '' : lang} disabled={busy} {...(other ? {} : errors.at('lang'))} onChange={e => {
        custom(!e.currentTarget.value);
        edit(setLang)(e);
      }}>
        {choices.map(tag => <option key={tag} value={tag}>{languageName(tag)}</option>)}
        <option value="">{t('pages.Site.another_language')}</option>
      </Select>
      {!other && errors.note('lang')}
      <small>{t('pages.Site.tells_browsers_and_screen_readers')}</small>
    </label>
    {other && <label>{t('pages.Site.language_code')}
      <Input required value={lang} disabled={busy} placeholder={t('pages.Site.for_example_ca_or_sr')} onInput={edit(setLang)} {...errors.at('lang')} />
      {errors.note('lang')}
    </label>}
    <label>{t('publish.zones.title')}
      <Select value={zone} disabled={busy} onChange={edit(setZone)} {...errors.at('timeZone', 'zone-help')}>
        {!site.timeZone && <option value="">{t('publish.zones.unset')}</option>}
        {zones(zone || 'UTC').map(each => <option key={each} value={each}>{each === zone || each === HERE ? zoneName(each) : zoneText(each)}</option>)}
      </Select>
      {errors.note('timeZone')}
      <small id="zone-help">{t('publish.zones.hint')}</small>
    </label>
    {unclear && <div class="zone-days"><DaysQuestion about={unclear} busy={busy} answer={is => void submit({ ...answers, midnightDates: is })} /></div>}
    {turning && <TurningQuestion about={turning} busy={busy} yes={() => void submit({ ...answers, pagesChangeLanguage: true })} no={() => turn(undefined)} />}
    <label class="check"><input type="checkbox" checked={search} disabled={busy} aria-describedby="search-help"
      onChange={e => { note(''); setSearch(e.currentTarget.checked); }} /> {t('pages.Site.publish_a_search_file')}</label>
    <p id="search-help">{t('pages.Site.puts_the_titles_and_texts', { code: <code>/search.json</code> })}</p>
    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy || !name.trim() || !lang.trim() || !changed}>
        {busy ? t('pages.Site.saving') : t('pages.Site.save_changes')}
      </Button>
      {errors.rest()}
      {notice && <span role="status">{notice}</span>}
    </div>
  </form>;
}

/** The languages of the site besides its own one. */
export function OtherLanguages({ site, saved }: { site: SiteRow; saved: (site: SiteRow) => void }) {
  const others = site.languages?.slice(1) ?? [];
  const [next, choose] = useState('');
  const [other, custom] = useState(false);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const { done } = useUnsaved(!!next);
  const [turning, ask] = useState<Turning & { languages: string[] }>();
  async function save(languages: string[], turn?: true) {
    wait(true);
    errors.clear();
    ask(undefined);
    try {
      const now = await saveSite(site.id, { languages, ...(turn && { pagesChangeLanguage: turn }) });
      if (now) {
        done();
        choose('');
        custom(false);
        saved(now);
        deskChanged();
      }
    } catch (cause) {
      const turns = turningIn(cause);
      if (turns) ask({ ...turns, languages });
      else errors.fail(cause);
    }
    wait(false);
  }
  const tags = others.map(({ lang }) => lang);
  // Whoever came to add a language begins with it, and not at the language of the site above.
  const card = useRef<HTMLFormElement>(null);
  useEffect(() => {
    if (new URLSearchParams(location.search).get('part') !== 'languages') return;
    stay('?tab=Site%20settings');
    card.current?.scrollIntoView?.({ block: 'start' });
    card.current?.querySelector('select')?.focus({ preventScroll: true });
  }, []);
  const pick = (tag: string) => { errors.clear(); ask(undefined); choose(tag); };
  return <form ref={card} class="settings-card" onSubmit={e => { e.preventDefault(); void save([...tags, next.trim()]); }}>
    <h2>{t('pages.Site.other_languages')}</h2>
    <p>{t('pages.Site.other_languages_what')}</p>
    {others.length > 0 && <>
      <ul class="settings-list">
        {others.map(({ lang, name, folder }) => <li class="settings-row" key={lang}>
          <span><strong lang={lang}>{name}</strong> <code>/{folder}/</code></span>
          <Button disabled={busy} aria-label={t('pages.Site.remove_language', { name })} onClick={() => void save(tags.filter(tag => tag !== lang))}>{t('pages.Site.remove')}</Button>
        </li>)}
      </ul>
      <p>{t('pages.Site.where_to_translate', { languages: <a class="content-link" href="?tab=Languages" onClick={follow}>{t('pages.settingsTabs.languages')}</a> })}</p>
    </>}
    <label>{t('pages.Site.add_a_language')}
      <Select value={other ? '-' : next} disabled={busy} {...(other ? {} : errors.at('languages'))} onChange={e => {
        const tag = e.currentTarget.value;
        custom(tag === '-');
        pick(tag === '-' ? '' : tag);
      }}>
        <option value="">{t('pages.Site.choose_a_language')}</option>
        {LANGUAGES.filter(tag => tag !== site.lang && !tags.includes(tag)).map(tag => <option key={tag} value={tag}>{languageName(tag)}</option>)}
        <option value="-">{t('pages.Site.another_language')}</option>
      </Select>
    </label>
    {other && <label>{t('pages.Site.language_code')}
      <Input value={next} disabled={busy} placeholder={t('pages.Site.for_example_ca_or_sr')} onInput={e => pick(e.currentTarget.value)} {...errors.at('languages')} />
    </label>}
    {errors.note('languages')}
    {turning && <TurningQuestion about={turning} busy={busy} yes={() => void save(turning.languages, true)} no={() => ask(undefined)} />}
    <div class="settings-actions">
      <Button type="submit" disabled={busy || !next.trim() || !!turning}>{busy ? t('pages.Site.saving') : t('pages.Site.add')}</Button>
      {errors.rest()}
    </div>
  </form>;
}

/** Whether changes need somebody else's approval before they reach the site. */
function Policy({ siteId }: { siteId: string }) {
  const path = '/sites/' + encodeURIComponent(siteId) + '/policy';
  const [required, setRequired] = useState<boolean>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  useEffect(() => {
    request<{ requireApproval: boolean }>(path).then(policy => setRequired(policy.requireApproval), e => fail(messageOf(e)));
  }, [path]);
  const change = async (requireApproval: boolean) => {
    wait(true);
    fail('');
    setRequired(requireApproval);
    try {
      setRequired((await request<{ requireApproval: boolean }>(path, { method: 'PUT', body: { requireApproval } })).requireApproval);
    } catch (e) {
      setRequired(!requireApproval);
      fail(messageOf(e));
    } finally {
      wait(false);
    }
  };
  return <section class="settings-card">
    <h2>{t('pages.Site.publishing')}</h2>
    <label class="check"><input type="checkbox" checked={!!required} disabled={busy || required === undefined || !can('manageSettings')}
      onChange={e => void change(e.currentTarget.checked)} /> {t('pages.Site.require_approval_before_publishing')}</label>
    <p>{t('pages.Site.pages_collection_items_forms_the')}</p>
    {error && <Problem>{error}</Problem>}
  </section>;
}

export function LiveSite({ site }: { site: SiteRow }) {
  const [status, setStatus] = useState<Status>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let gone = false;
    const poll = async () => {
      const next = document.hidden ? undefined : await readStatus().catch(() => undefined);
      if (gone) return;
      if (next) setStatus(next);
      timer = setTimeout(poll, next?.state === 'building' ? 1500 : 10_000);
    };
    void poll();
    return () => { gone = true; clearTimeout(timer); };
  }, []);
  async function update() {
    wait(true);
    fail('');
    try {
      setStatus(await rebuild());
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  const pages = status?.pages ?? 0;
  const state = busy ? 'building' : status?.state;
  const deploy = deployLine(status?.deploy ?? null);
  return <section class="settings-card">
    <div class="settings-row">
      <div>
        <h2>{t('pages.Site.live_site')}</h2>
        <p role="status">
          {!state ? t('pages.Site.checking')
            : state === 'building' ? t('pages.Site.updating')
              : state === 'failed' ? t('pages.Site.not_up_to_date', { error: status!.error })
                : pages ? t('pages.Site.up_to_date', { pages, value: pages === 1 ? t('pages.Site.page') : t('pages.Site.pages') }) : t('pages.Site.nothing_published_yet')}
        </p>
        {deploy && <p>{deploy}</p>}
        {error && <Problem>{error}</Problem>}
      </div>
      <div class="settings-actions">
        {pages > 0 && <a class="g-button" href={site.openUrl} target="_blank" rel="noopener">{t('pages.Site.view_site')}</a>}
        {can('publish') && <Button disabled={state === 'building'} onClick={update}>{state === 'failed' ? t('pages.Site.try_again') : t('pages.Site.update_now')}</Button>}
      </div>
    </div>
    {can('edit') && pages > 0 && <div class="settings-row">
      <p>{t('pages.Site.take_the_published_site_with')}</p>
      <a class="g-button" href="/api/editor/export.zip">{t('pages.Site.download_static_site_zip')}</a>
    </div>}
  </section>;
}

/** A site without a starter has none, and its other settings need not wait. */
function OwnDetails({ siteId }: { siteId: string }) {
  const { screen } = useScreen<typeof import('./Details')>(() => {
    const url = './details.js';
    return import.meta.env.DEV ? import('./Details') : import(/* @vite-ignore */ url);
  });
  return screen ? <screen.Details siteId={siteId} /> : null;
}

export function Site({ id, rename }: { id: string; rename: (name: string) => void }) {
  const owner = can('manageSettings');
  const [site, setSite] = useState<SiteRow>();
  const [failed, fail] = useState(false);
  const [attempt, again] = useState(0);
  const [Deploy, setDeploy] = useState<typeof import('./Deploy').Deploy | null>(null);
  useEffect(() => {
    fail(false);
    void readSite(id).then(setSite, () => fail(true));
    if (!owner) return;
    const url = './deploy.js';
    void (import.meta.env.DEV ? import('./Deploy') : import(/* @vite-ignore */ url))
      .then(mod => setDeploy(() => mod.Deploy), () => fail(true));
  }, [id, owner, attempt]);
  function saved(next: SiteRow) {
    setSite(next);
    rename(next.name);
  }
  if (!site) return failed ? <LoadError retry={() => again((n) => n + 1)}>{t('pages.Site.failed')}</LoadError> : <Skeleton label={t('pages.Site.loading')} lines={6} />;
  return <div class="settings-panel">
    {owner
      ? <General site={site} saved={saved} />
      : <section class="settings-card">
        <h2>{site.name}</h2>
        <p>{site.effectiveUrl ?? t('pages.Site.no_public_address_yet')} {t('pages.Site.only_owners_can_change_these')}</p>
      </section>}
    {can('publish') && <OwnDetails siteId={site.id} />}
    {owner && <OtherLanguages site={site} saved={saved} />}
    <LiveSite site={site} />
    <section class="settings-card">
      <h2>{t('pages.Site.address_of_the_editor')}</h2>
      <EditorAddress label={t('pages.Site.sign_in_here')} />
      <p>{t('pages.Site.put_edit_behind_an_address', { code: <code>{t('pages.Site.edit')}</code> })}</p>
    </section>
    <Policy siteId={site.id} />
    {owner && (Deploy ? <Deploy site={site} saved={saved} /> : failed ? <LoadError retry={() => again((n) => n + 1)}>{t('pages.Site.couldnt_load_the_deploy_settings')}</LoadError> : <Skeleton label={t('pages.Site.loading_deploy_settings')} />)}
    {owner && <HostPart part="SiteSwitch" />}
    <p class="settings-note">{t('pages.Site.site_id')} <code>{site.id}</code></p>
  </div>;
}
