import { useEffect, useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { HERE, zoneName, zones } from '../collections/zones';
import { knowZone } from '../publish/siteZone';
import { can } from '../state/role';
import { zoneWords } from '../words/zones';
import { Button, Input, Select } from '../ui/controls';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { addressDoubt, deployLine, readSite, readStatus, rebuild, saveSite, type Site as SiteRow, type Status } from './liveApi';

const LANGUAGES = [
  'en', 'en-GB', 'en-US', 'ar', 'cs', 'da', 'de', 'el', 'es', 'es-MX', 'fi', 'fr', 'he', 'hi', 'hu', 'id', 'it', 'ja',
  'ko', 'nl', 'no', 'pl', 'pt', 'pt-BR', 'ro', 'ru', 'sv', 'tr', 'uk', 'vi', 'zh-Hans', 'zh-Hant',
];
const names = new Intl.DisplayNames(undefined, { type: 'language' });
function languageName(tag: string): string {
  try {
    return names.of(tag) ?? tag;
  } catch {
    return tag;
  }
}

function General({ site, saved }: { site: SiteRow; saved: (site: SiteRow) => void }) {
  const [name, setName] = useState(site.name);
  const [url, setUrl] = useState(site.publicUrl ?? '');
  const [lang, setLang] = useState(site.lang);
  const [search, setSearch] = useState(site.search);
  const [zone, setZone] = useState(site.timeZone ?? '');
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
    errors.clear();
    set(e.currentTarget.value);
  };
  async function submit(e: Event) {
    e.preventDefault();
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
      const next = await saveSite(site.id, change);
      if (!next) return;
      setName(next.name);
      setUrl(next.publicUrl ?? '');
      setLang(next.lang);
      setSearch(next.search);
      setZone(next.timeZone ?? '');
      knowZone(next.timeZone);
      custom(false);
      saved(next);
      note('Settings saved.');
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  const preset = !site.publicUrl && site.effectiveUrl;
  const choices = LANGUAGES.includes(lang) || other ? LANGUAGES : [lang, ...LANGUAGES];
  return <form class="settings-card" onSubmit={submit}>
    <h2>General</h2>
    <label>Site name
      <Input class="plain" required maxLength={120} value={name} disabled={busy} onInput={edit(setName)} {...errors.at('name')} />
      {errors.note('name')}
    </label>
    <label>Public address
      <Input type="text" inputMode="url" autocomplete="url" value={url} disabled={busy} onInput={edit(setUrl)}
        placeholder={preset || 'https://www.example.com'} {...errors.at('publicUrl', 'address-help')} />
      {errors.note('publicUrl')}
      <small id="address-help">{preset
        ? `Set by the server: ${preset}. Enter another address to use that instead.`
        : 'Where visitors find this site. Search engines, feeds and shared links use it. Without it, Gesso leaves out the sitemap and canonical links.'}</small>
    </label>
    <label>Language
      <Select value={other ? '' : lang} disabled={busy} {...(other ? {} : errors.at('lang'))} onChange={e => {
        custom(!e.currentTarget.value);
        edit(setLang)(e);
      }}>
        {choices.map(tag => <option key={tag} value={tag}>{languageName(tag)}</option>)}
        <option value="">Another language…</option>
      </Select>
      {!other && errors.note('lang')}
      <small>Tells browsers and screen readers how to read your pages aloud and translate them.</small>
    </label>
    {other && <label>Language code
      <Input required value={lang} disabled={busy} placeholder="For example, ca or sr-Latn" onInput={edit(setLang)} {...errors.at('lang')} />
      {errors.note('lang')}
    </label>}
    <label>{zoneWords.title}
      <Select value={zone} disabled={busy} onChange={edit(setZone)} {...errors.at('timeZone', 'zone-help')}>
        {!site.timeZone && <option value="">{zoneWords.unset}</option>}
        {zones(zone || 'UTC').map(each => <option key={each} value={each}>{each === zone || each === HERE ? zoneName(each) : each.replace(/_/g, ' ')}</option>)}
      </Select>
      {errors.note('timeZone')}
      <small id="zone-help">{zoneWords.hint}</small>
    </label>
    <label class="check"><input type="checkbox" checked={search} disabled={busy} aria-describedby="search-help"
      onChange={e => { note(''); setSearch(e.currentTarget.checked); }} /> Publish a search file</label>
    <p id="search-help">Puts the titles and texts of all public pages and items in <code>/search.json</code>, for a search box on
      this site or another app. Pages hidden from search engines and private collections are left out.</p>
    <div class="settings-actions">
      <Button variant="primary" type="submit" disabled={busy || !name.trim() || !lang.trim() || !changed}>
        {busy ? 'Saving…' : 'Save changes'}
      </Button>
      {errors.rest()}
      {notice && <span role="status">{notice}</span>}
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
    <h2>Publishing</h2>
    <label class="check"><input type="checkbox" checked={!!required} disabled={busy || required === undefined || !can('manageSettings')}
      onChange={e => void change(e.currentTarget.checked)} /> Require approval before publishing</label>
    <p>Pages, collection items, forms, the appearance, unpublishing and deleting then wait until somebody else has
      approved exactly that change. Owners can go ahead alone with a reason, which the audit log keeps. They also give
      a reason to change these site settings or a plugin.</p>
    {error && <p role="alert">{error}</p>}
  </section>;
}

function LiveSite({ site }: { site: SiteRow }) {
  const [status, setStatus] = useState<Status>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let gone = false;
    const poll = async () => {
      const next = await readStatus().catch(() => undefined);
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
      fail((cause as Error).message);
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
        <h2>Live site</h2>
        <p role="status">
          {!state ? 'Checking…'
            : state === 'building' ? 'Updating…'
              : state === 'failed' ? `Not up to date. ${status!.error}`
                : pages ? `Up to date, ${pages} ${pages === 1 ? 'page' : 'pages'}.` : 'Nothing published yet.'}
        </p>
        {deploy && <p>{deploy}</p>}
        {error && <p role="alert">{error}</p>}
      </div>
      <div class="settings-actions">
        {pages > 0 && <a class="g-button" href={site.effectiveUrl ?? '/'} target="_blank" rel="noopener">View site</a>}
        {can('publish') && <Button disabled={state === 'building'} onClick={update}>{state === 'failed' ? 'Try again' : 'Update now'}</Button>}
      </div>
    </div>
    {can('edit') && pages > 0 && <div class="settings-row">
      <p>Take the published site with you, to keep a copy or to host it yourself.</p>
      <a class="g-button" href="/api/editor/export.zip">Download static site (.zip)</a>
    </div>}
  </section>;
}

export function Site({ id, rename }: { id: string; rename: (name: string) => void }) {
  const owner = can('manageSettings');
  const [site, setSite] = useState<SiteRow>();
  const [failed, fail] = useState('');
  const [Deploy, setDeploy] = useState<typeof import('./Deploy').Deploy | null>(null);
  useEffect(() => {
    void readSite(id).then(setSite, e => fail(e.message));
    if (!owner) return;
    const url = './deploy.js';
    void (import.meta.env.DEV ? import('./Deploy') : import(/* @vite-ignore */ url))
      .then(mod => setDeploy(() => mod.Deploy), () => fail('Couldn’t load the deploy settings.'));
  }, [id, owner]);
  function saved(next: SiteRow) {
    setSite(next);
    rename(next.name);
  }
  if (!site) return <p role={failed ? 'alert' : 'status'}>{failed || 'Loading…'}</p>;
  return <div class="settings-panel">
    {owner
      ? <General site={site} saved={saved} />
      : <section class="settings-card">
        <h2>{site.name}</h2>
        <p>{site.effectiveUrl ?? 'No public address yet.'} Only owners can change these settings.</p>
      </section>}
    <LiveSite site={site} />
    <Policy siteId={site.id} />
    {owner && (Deploy ? <Deploy site={site} saved={saved} /> : <p role="status">{failed || 'Loading deploy settings…'}</p>)}
    <p class="settings-note">Site ID <code>{site.id}</code></p>
  </div>;
}
