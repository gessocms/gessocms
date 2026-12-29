import { render } from 'preact';
import { useState } from 'preact/hooks';
import { allCollections } from '../collections/collectionList';
import { readSite, type Tongue } from '../pages/liveApi';
import { tabUrl } from '../pages/settingsTabs';
import { can, everywhere } from '../state/role';
import { Button, Dialog, Select } from '../ui/controls';
import { Badge, Empty, Skeleton } from '../ui/kit';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { follow, go, useSearch } from '../ui/route';
import { Screen } from '../ui/Screen';
import { FormWords } from './FormWords';
import { MenuWords } from './MenuWords';
import { editorOf, placeOf, readOverview, readVersions, readWaiting, shownPath, type Kind, type Row } from './api';
import { stateOf } from './state';
import { Translate } from './Translate';
import './languages.css';
import { t } from '../words';

/** What the site says in its other languages, and one page of it beside its translation. */
export function Languages({ siteId }: { siteId: string }) {
  const at = new URLSearchParams(useSearch());
  const { value: site, error, reload } = useLoaded(() => readSite(siteId), [siteId]);
  const { value: collections } = useLoaded(() => allCollections(siteId), [siteId]);
  if (error) return <Screen><LoadError retry={reload}>{t('languages.Languages.failed')}</LoadError></Screen>;
  if (!site) return <Screen><Skeleton rows label={t('languages.Languages.loading')} /></Screen>;
  const [main, ...others] = site.languages ?? [];
  const [kind, id] = (at.get('translate') ?? '').split('/');
  const of = at.get('of') ?? 'pages';
  const asked = at.get('lang') ?? '';
  // What was written in another language can be translated into the main one.
  if (main && (kind === 'page' || kind === 'item') && id && site.languages!.some(({ lang }) => lang === asked))
    return <Translate key={kind + id + asked} kind={kind} id={id} lang={asked} siteId={siteId} back={placeOf(asked, { of })} />;
  const tongue = others.find(({ lang }) => lang === asked) ?? others[0];
  if (!main || !tongue)
    return (
      <Screen>
        <Empty title={t('languages.Languages.one')} action={can('manageSettings') && <a class="g-button" href={tabUrl('Site settings') + '&part=languages'} onClick={follow}>{t('languages.Languages.settings')}</a>}>
          {can('manageSettings') ? t('languages.Languages.one_yours') : t('languages.Languages.one_how')}
        </Empty>
      </Screen>
    );
  const parts: [string, string][] = [
    ['pages', t('pages.settingsTabs.pages')],
    ...(collections ?? []).map(({ id, name }): [string, string] => [id, name]),
    ...(everywhere() ? [['parts', t('pages.settingsTabs.shared_parts')] as [string, string]] : []),
    ...(everywhere() && collections?.some(({ route }) => route) ? [['templates', t('pages.settingsTabs.templates')] as [string, string]] : []),
    ...(can('publish') && everywhere() ? [['menu', t('languages.Languages.menu')], ['forms', t('languages.Languages.forms')]] as [string, string][] : []),
  ];
  return (
    <Screen about={of === 'menu' || of === 'forms' ? t('languages.Languages.about_words') : t('languages.Languages.about')}>
      <div class="lang-tools">
        <label>{t('languages.Languages.into')}
          <Select value={tongue.lang} onChange={(e) => go(placeOf(e.currentTarget.value, { of }))}>
            {others.map(({ lang, name }) => <option key={lang} value={lang} lang={lang}>{name}</option>)}
          </Select>
        </label>
        <label>{t('languages.Languages.what')}
          <Select value={of} onChange={(e) => go(placeOf(tongue.lang, { of: e.currentTarget.value }))}>
            {parts.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
          </Select>
        </label>
      </div>
      {of === 'menu' ? <MenuWords key={tongue.lang} siteId={siteId} tongue={tongue} main={main} />
        : of === 'forms' ? <FormWords key={tongue.lang} siteId={siteId} tongue={tongue} main={main} />
        : <List key={tongue.lang + of} siteId={siteId} tongue={tongue} of={of} />}
    </Screen>
  );
}

function loadMany(): Promise<typeof import('../pages/ManyPages')> {
  const url = './manyPages.js';
  return import.meta.env.DEV ? import('../pages/ManyPages') : import(/* @vite-ignore */ url);
}

/** Publish every translated page that visitors do not see as it is. */
function PublishAll({ siteId, lang, done }: { siteId: string; lang: string; done: () => void }) {
  const { value, reload } = useLoaded((signal) => readWaiting(siteId, lang, signal), [siteId, lang]);
  const [failed, fail] = useState(false);
  if (!value?.pages.length) return null;
  const open = async () => {
    fail(false);
    try {
      const { openMany } = await loadMany();
      const held = value.pages.filter(({ state }) => state !== 'done').map(({ id, state }) => [id, state === 'missing' ? t('languages.Languages.held_missing') : t('languages.Languages.held_outdated')]);
      openMany({ siteId, action: 'publish', ids: value.pages.map(({ id }) => id), held: Object.fromEntries(held), done: () => {
        reload();
        done();
      } });
    } catch {
      fail(true);
    }
  };
  return (
    <div class="lang-all">
      <p>{value.more ? t('languages.Languages.waiting_more', { count: value.pages.length }) : t('languages.Languages.waiting', { count: value.pages.length })}</p>
      <Button onClick={() => void open()}>{t('languages.Languages.publish_all')}</Button>
      {failed && <Problem>{t('pages.Library.couldnt_open_this_reload_and')}</Problem>}
    </div>
  );
}

/** Everything of one kind in the main language, with where its translation stands. */
function List({ siteId, tongue: { lang, name }, of }: { siteId: string; tongue: Tongue; of: string }) {
  const { value, error, reload, set } = useLoaded((signal) => readOverview(siteId, lang, of, '', signal), [siteId, lang, of]);
  const [busy, wait] = useState(false);
  const [failed, fail] = useState(false);
  const more = async () => {
    wait(true);
    fail(false);
    try {
      const next = await readOverview(siteId, lang, of, value!.next!);
      set({ rows: [...value!.rows, ...next.rows], next: next.next });
    } catch {
      fail(true);
    }
    wait(false);
  };
  if (error) return <LoadError retry={reload}>{t('languages.Languages.failed')}</LoadError>;
  if (!value) return <Skeleton rows label={t('languages.Languages.loading')} />;
  if (!value.rows.length) return <p>{t('languages.Languages.nothing')}</p>;
  return (
    <>
      {of === 'pages' && can('publish') && <PublishAll siteId={siteId} lang={lang} done={reload} />}
      <ul class="rows">
        {value.rows.map((row) => <Line key={row.id} row={row} name={name} url={placeOf(lang, { of, translate: row })} />)}
      </ul>
      {failed && <LoadError retry={more}>{t('languages.Languages.failed')}</LoadError>}
      {value.next && !failed && <div class="lang-more"><Button disabled={busy} onClick={more}>{t('languages.Languages.more')}</Button></div>}
    </>
  );
}

function Line({ row, name, url }: { row: Row; name: string; url: string }) {
  const { tone, words } = stateOf(row);
  return (
    <li>
      <div>
        <a href={url} onClick={follow}>{row.title || t('languages.Languages.untitled')}</a>
        <p>{row.own ? shownPath(row.own.path) ?? row.own.title : shownPath(row.path)}{row.own?.live === false && <> · {t('languages.Languages.draft')}</>}</p>
      </div>
      <Badge tone={tone}>{words}</Badge>
      <a class="g-button" href={url} onClick={follow} aria-label={row.own ? t('languages.Languages.open_translation', { title: row.title, name }) : t('languages.Languages.translate_into', { title: row.title, name })}>{row.own ? t('languages.Languages.open') : t('languages.Languages.translate')}</a>
    </li>
  );
}

/** The languages of the page or the item that is open, over whatever is on screen. */
export function openLanguages(kind: Kind, id: string): void {
  const place = document.body.appendChild(document.createElement('div'));
  const close = () => {
    render(null, place);
    place.remove();
  };
  render(<Versions kind={kind} id={id} close={close} />, place);
}

export function Versions({ kind, id, close }: { kind: Kind; id: string; close: () => void }) {
  const { value, error, reload } = useLoaded((signal) => readVersions(kind, id, signal), [kind, id]);
  return (
    <Dialog title={t('pages.settingsTabs.languages')} class="lang-dialog" onDismiss={close}>
      {error ? <LoadError retry={reload}>{t('languages.Languages.failed')}</LoadError> : !value && <Skeleton label={t('languages.Languages.loading')} />}
      {value && <ul class="lang-versions">
        {value.languages.map((one) => {
          const { tone, words } = one.original ? { tone: 'plain' as const, words: t('languages.Languages.original') } : stateOf(one);
          return (
            <li key={one.lang}>
              <div>
                <strong lang={one.lang}>{one.name}</strong>
                <p>{one.current ? t('languages.Languages.this_one') : shownPath(one.own?.path) ?? ''}</p>
              </div>
              <Badge tone={tone}>{words}</Badge>
              {!one.original && <a class="g-button" href={placeOf(one.lang, { translate: { kind, id: value.original } })} aria-label={t('languages.Languages.translate_to', { name: one.name })}>{t('languages.Languages.translate')}</a>}
              {!one.current && one.own && <a class="g-button g-button--ghost" href={editorOf(kind, one.own.id)} aria-label={t('languages.Languages.open_in', { name: one.name })}>{t('languages.Languages.open')}</a>}
            </li>
          );
        })}
      </ul>}
    </Dialog>
  );
}
