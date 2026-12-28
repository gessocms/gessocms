import { Button, Input } from '../ui/controls';
import type { ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import type { SiteTools } from './Library';
import { can, everywhere } from '../state/role';
import { collectionsChanged } from '../collections/changed';
import { follow } from '../ui/route';
import type { Collection } from '../collections/model';
import { loadMediaPicker } from '../media/load';
import { Skeleton } from '../ui/kit';
import { LoadError, startAgain } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { askedTab, SETTINGS_TABS, tabLabel, WHOLE } from './settingsTabs';
import { signOut } from './signOut';
import { t } from '../words';
import { LANGUAGE } from '../words/speak';

type Props = SiteTools & {
  writer: boolean; tab: string; select: (tab: string) => void;
  /** The collections without an entry in the menu. */
  more: Collection[];
  /** Shown inside another screen, which has the title. */
  inside?: boolean;
};
type Product = { id: string; name: string; detail: string; layout?: boolean };
const layouts: Product[] = [
  { id: 'landing', name: t('pages.Workspace.landing_page'), detail: t('pages.Workspace.headline_introduction_and_call_to'), layout: true },
  { id: 'article', name: t('pages.Workspace.article'), detail: t('pages.Workspace.a_starting_point_for_long'), layout: true },
];

function KitForm({ site, kit }: Props & { kit: Product }) {
  const [name, setName] = useState(kit.name);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors({ slug: 'name' });
  const [saved, save] = useState<{ id: string; name: string }>();
  useUnsaved(!saved && name.trim() !== kit.name);
  const submit = async (event: Event) => {
    event.preventDefault();
    if (busy || !name.trim()) return;
    wait(true);
    errors.clear();
    try {
      save(await request('/sites/' + encodeURIComponent(site.id) + '/collections', {
        method: 'POST', body: { name: name.trim(), kit: kit.id, related: true, pages: true, language: LANGUAGE },
      }));
      collectionsChanged();
    } catch (cause) {
      errors.fail(!(cause instanceof RequestError) ? new Error(t('pages.Workspace.connection_interrupted_check_your_change'))
        : cause.status === 409 && cause.code !== 'other_account' ? fieldProblem('name', t('pages.Workspace.that_collection_already_exists_choose'))
        : cause);
    } finally { wait(false); }
  };
  return <form class="name-form" onSubmit={submit}>
    {!saved && <>
      <label>{t('pages.Workspace.collection_name')}
        <Input required disabled={busy} value={name} onInput={e => { errors.clear(); setName(e.currentTarget.value); }}
          {...errors.at('name')} />
        {errors.note('name')}
      </label>
      <Button variant="primary" type="submit" disabled={busy || !name.trim()}>{busy ? t('pages.Workspace.saving') : t('pages.Workspace.install_kit')}</Button>
    </>}
    {errors.rest()}
    {saved && <p role="status">{t('pages.Workspace.installed', { name: saved.name })} <a class="g-button g-button--ghost" href={'?collection=' + encodeURIComponent(saved.id)} onClick={follow}>{t('pages.Workspace.open', { name: saved.name })}</a></p>}
  </form>;
}

const KINDS = { '': t('pages.Workspace.all'), layouts: t('pages.Workspace.page_layouts'), kits: t('pages.settingsTabs.collections'), plugins: t('pages.Workspace.plugins') };

function Marketplace(props: Props) {
  const [filter, choose] = useState(askedTab(location.search) === 'Plugins' ? 'plugins' : '');
  const [active, open] = useState('');
  const [kits, setKits] = useState<Product[]>([]);
  const [failed, fail] = useState(false);
  const read = () => {
    fail(false);
    void request<{ kits: (Product & { description: string })[] }>(`/kits?language=${LANGUAGE}`).then(
      found => setKits(found.kits.map(({ id, name, description }) => ({ id, name, detail: description }))), () => fail(true));
  };
  useEffect(read, []);
  const catalog = [...layouts, ...kits];
  return <Screen about={t('pages.Workspace.bundled_by_gesso_start_a')}>
    <div class="view-toggle catalog-filter" role="group" aria-label={t('pages.settingsTabs.marketplace')}>
      {Object.entries(KINDS).map(([kind, label]) =>
        <button type="button" key={kind} aria-pressed={filter === kind} onClick={() => choose(kind)}>{label}</button>)}
    </div>
    {filter !== 'plugins' && <div class="catalog">
      {catalog.filter(item => !filter || Boolean(item.layout) === (filter === 'layouts')).map(item =>
        <article key={item.id}>
          <div aria-hidden="true" class={'cover cover-' + item.id}>{item.layout ? item.id === 'article' ? t('pages.Workspace.aa') : '↗' : <i />}</div>
          <small>{item.layout ? t('pages.Workspace.page_layout') : t('pages.Workspace.collection_kit')}</small>
          <h2>{item.name}</h2><p>{item.detail}</p>
          {props.writer && (item.layout ?
            <Button onClick={() => props.useLayout(item.id)}>{t('pages.Workspace.use_layout')}</Button> :
            can('manageSchema') && <Button aria-expanded={active === item.id} onClick={() => open(active === item.id ? '' : item.id)}>
              {active === item.id ? t('pages.Workspace.close') : t('pages.Workspace.set_up_kit')}
            </Button>)}
          {active === item.id && <KitForm {...props} kit={item} />}
        </article>)}
      {failed && filter !== 'layouts' && <LoadError retry={read}>{t('pages.Workspace.couldnt_load_the_collection_kits')}</LoadError>}
    </div>}
    {!filter && <h2>{t('pages.Workspace.plugins')}</h2>}
    {(!filter || filter === 'plugins') && <Workspace {...props} tab="Plugins" inside />}
  </Screen>;
}

/** The screen loads this next, so it is asked for with it and not after it. The screen says itself when it does not come. */
function nextTo(tab: string): string | undefined {
  if (tab === 'Themes') return './look.js';
  if (tab !== 'Collections') return;
  const asked = new URLSearchParams(location.search);
  if (asked.has('item') || asked.has('new')) return './item.js';
  return asked.has('collection') && !asked.has('show') ? './items.js' : undefined;
}

async function loadPanel(tab: string, props: Props): Promise<ComponentType> {
  const next = nextTo(tab);
  if (next && !import.meta.env.DEV) import(/* @vite-ignore */ next).catch(() => {});
  const { select, site, writer } = props;
  const siteId = site.id;
  if (tab === 'Analytics') {
    const url = './analytics.js';
    const { Analytics } = import.meta.env.DEV ? await import('./Analytics') : await import(/* @vite-ignore */ url);
    return () => <Analytics siteId={siteId} writer={writer} />;
  }
  if (['Plugins','Integrations'].includes(tab)) {
    const url = './extensions.js';
    const { Extensions } = import.meta.env.DEV ? await import('./Extensions') : await import(/* @vite-ignore */ url);
    return () => <Extensions tab={tab} siteId={siteId} writer={writer} />;
  }
  if (['Themes', 'Components', 'Navigation'].includes(tab)) {
    const url = './appearance.js';
    const { Appearance } = import.meta.env.DEV ? await import('./Appearance') : await import(/* @vite-ignore */ url);
    return () => <Appearance tab={tab} siteId={siteId} writer={writer} />;
  }
  if (tab === 'Forms') {
    const url = './forms.js';
    const { Forms } = import.meta.env.DEV ? await import('./Forms') : await import(/* @vite-ignore */ url);
    return () => <Forms siteId={siteId} writer={can('publish')} />;
  }
  if (tab === 'Head office') {
    const url = './brand.js';
    const { Brand } = import.meta.env.DEV ? await import('../brand/Brand') : await import(/* @vite-ignore */ url);
    return () => <Brand siteId={siteId} />;
  }
  if (tab === 'Import') {
    const url = './imports.js';
    const { Imports } = import.meta.env.DEV ? await import('../imports/Imports') : await import(/* @vite-ignore */ url);
    return () => <Imports siteId={siteId} />;
  }
  if (tab === 'Media') {
    const { MediaPicker } = await loadMediaPicker();
    return () => <Screen><MediaPicker inline onClose={() => select('Overview')} /></Screen>;
  }
  if (tab === 'More') {
    const url = './collections.js';
    const { Collections } = import.meta.env.DEV ? await import('../collections/Collections') : await import(/* @vite-ignore */ url);
    return () => <Collections siteId={siteId} more={props.more} />;
  }
  if (tab === 'Collections') {
    const url = './collections.js';
    const { Collections } = import.meta.env.DEV ? await import('../collections/Collections') : await import(/* @vite-ignore */ url);
    return () => <Collections siteId={siteId} />;
  }
  if (tab === 'AI apps') {
    const url = './connect.js';
    const { Connect } = import.meta.env.DEV ? await import('../connect/Connect') : await import(/* @vite-ignore */ url);
    return () => <Connect />;
  }
  if (tab === 'API keys') {
    const url = './apiKeys.js';
    const { ApiKeys } = import.meta.env.DEV ? await import('../connect/ApiKeys') : await import(/* @vite-ignore */ url);
    return () => <ApiKeys siteId={siteId} settings={can('manageSettings')} />;
  }
  if (tab === 'Outside code') {
    const url = './outside.js';
    const { OutsideCode } = import.meta.env.DEV ? await import('../outside/Code') : await import(/* @vite-ignore */ url);
    return () => <OutsideCode siteId={siteId} />;
  }
  if (tab === 'Other sites') {
    const url = './sites.js';
    const { Sites } = import.meta.env.DEV ? await import('../installations/Sites') : await import(/* @vite-ignore */ url);
    return () => <Sites />;
  }
  if (tab === 'AI settings') {
    const url = './ai.js';
    const { AiPanel } = import.meta.env.DEV ? await import('../panels/ai/AiPanel') : await import(/* @vite-ignore */ url);
    return () => <AiPanel settingsOnly />;
  }
  if (tab === 'Site settings') {
    const url = './site.js';
    const { Site } = import.meta.env.DEV ? await import('./Site') : await import(/* @vite-ignore */ url);
    return () => <Site id={siteId} rename={props.rename} />;
  }
  if (tab === 'Preview links') {
    const url = './links.js';
    const { PreviewLinks } = import.meta.env.DEV ? await import('../share/Links') : await import(/* @vite-ignore */ url);
    return () => <PreviewLinks siteId={siteId} />;
  }
  if (tab === 'Webhooks') {
    const url = './webhooks.js';
    const { Webhooks } = import.meta.env.DEV ? await import('./Webhooks') : await import(/* @vite-ignore */ url);
    return () => <Webhooks />;
  }
  if (tab === 'Mail') {
    const url = './mail.js';
    const { Mail } = import.meta.env.DEV ? await import('./Mail') : await import(/* @vite-ignore */ url);
    return () => <Mail siteId={siteId} />;
  }
  if (tab === 'Audit log') {
    const url = './audit.js';
    const { Audit } = import.meta.env.DEV ? await import('./Audit') : await import(/* @vite-ignore */ url);
    return () => <Audit />;
  }
  if (tab === 'Backups') {
    const url = './backups.js';
    const { Backups } = import.meta.env.DEV ? await import('./Backups') : await import(/* @vite-ignore */ url);
    return () => <Backups />;
  }
  const url = './account.js';
  const { Account } = import.meta.env.DEV ? await import('../auth/Account') : await import(/* @vite-ignore */ url);
  return () => <Account inline close={() => void signOut()} />;
}


/** Panels that stand on a screen as they are. The others bring theirs, with buttons beside the title. */
const PLAIN = ['AI settings', 'Site settings', 'Mail'];
/** Where people fill in fields, one under the other. */
const FORMS = ['AI settings', 'Site settings', 'Mail', 'Integrations', 'Import', 'Navigation', 'Account'];

export function Workspace(props: Props) {
  const { tab, select, more } = props;
  const [Panel, setPanel] = useState<ComponentType | null>(null);
  const [failed, fail] = useState(false);
  const mine = Object.hasOwn(SETTINGS_TABS, tab);
  const refused = mine && tab !== 'Site settings' && !can('manageSettings');
  useEffect(() => {
    if (tab === 'Marketplace' || refused || (WHOLE.includes(tab) && !everywhere())) return;
    void loadPanel(tab, props).then(panel => setPanel(() => panel), () => fail(true));
  }, [tab, select, tab === 'More' && more]);
  if (WHOLE.includes(tab) && !everywhere()) return <Screen about={t('pages.Workspace.whole_site')} />;
  if (tab === 'Marketplace') return <Marketplace {...props} />;
  const form = FORMS.includes(tab);
  if (refused) return <Screen about={t('pages.Workspace.only_owners_can_manage', { tab: tabLabel(tab).toLowerCase() })} />;
  if (Panel) return props.inside || !PLAIN.includes(tab) ? <Panel /> : <Screen form={form}><Panel /></Screen>;
  const wait = failed ? <LoadError retry={startAgain}>{t('pages.Workspace.couldnt_load_settings_reload_to')}</LoadError>
    : <Skeleton rows={!form} label={t('pages.Workspace.loading')} />;
  return props.inside ? wait : <Screen form={form}>{wait}</Screen>;
}
