import { Button, Input } from '../ui/controls';
import type { ComponentChildren, ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { request, RequestError } from '../api/request';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import type { SiteTools } from './Library';
import { can } from '../state/role';
import { collectionsChanged } from '../collections/changed';
import { follow } from '../ui/route';
import { SETTINGS_TABS, tabLabel } from './settingsTabs';
import { t } from '../words';

type Props = SiteTools & {
  writer: boolean; tab: string; select: (tab: string) => void;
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
        method: 'POST', body: { name: name.trim(), kit: kit.id, related: true, pages: true },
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

const KINDS = { '': t('pages.Workspace.all'), layouts: t('pages.Workspace.page_layouts'), kits: t('pages.Workspace.collection_kits'), plugins: t('pages.Workspace.plugins') };

function Marketplace(props: Props) {
  const [filter, choose] = useState('');
  const [active, open] = useState('');
  const [kits, setKits] = useState<Product[]>([]);
  const [failed, fail] = useState(false);
  useEffect(() => {
    void request<{ kits: (Product & { description: string })[] }>('/kits').then(
      found => setKits(found.kits.map(({ id, name, description }) => ({ id, name, detail: description }))), () => fail(true));
  }, []);
  const catalog = [...layouts, ...kits];
  return <>
    <h1>{t('pages.Workspace.marketplace')}</h1>
    <p>{t('pages.Workspace.bundled_by_gesso_start_a')}</p>
    <div class="catalog-filter">
      {Object.entries(KINDS).map(([kind, label]) =>
        <button key={kind} aria-pressed={filter === kind} onClick={() => choose(kind)}>{label}</button>)}
    </div>
    {filter === 'plugins' ? <Workspace {...props} tab={t('pages.Workspace.plugins')} inside /> : <div class="catalog">
      {catalog.filter(item => !filter || Boolean(item.layout) === (filter === 'layouts')).map(item =>
        <article key={item.id}>
          <div aria-hidden="true" class={'cover cover-' + item.id}>{item.layout ? item.id === 'article' ? t('pages.Workspace.aa') : '↗' : <i />}</div>
          <small>{item.layout ? t('pages.Workspace.page_layout') : t('pages.Workspace.collection_kit')}</small>
          <h2>{item.name}</h2><p>{item.detail}</p>
          {props.writer && (item.layout ?
            <Button variant="primary" onClick={() => props.useLayout(item.id)}>{t('pages.Workspace.use_layout')}</Button> :
            can('manageSchema') && <Button variant="primary" aria-expanded={active === item.id} onClick={() => open(active === item.id ? '' : item.id)}>
              {active === item.id ? t('pages.Workspace.close') : t('pages.Workspace.set_up_kit')}
            </Button>)}
          {active === item.id && <KitForm {...props} kit={item} />}
        </article>)}
      {failed && filter !== 'layouts' && <p role="alert">{t('pages.Workspace.couldnt_load_the_collection_kits')} <a href="">{t('pages.Workspace.reload')}</a></p>}
    </div>}
  </>;
}

async function loadPanel(tab: string, props: Props): Promise<ComponentType> {
  const { select, site, writer } = props;
  const siteId = site.id;
  if (tab === 'Analytics') {
    const url = './analytics.js';
    const { Analytics } = import.meta.env.DEV ? await import('./Analytics') : await import(/* @vite-ignore */ url);
    return () => <Analytics siteId={siteId} writer={writer} />;
  }
  if ([t('pages.Workspace.plugins'),t('pages.Workspace.integrations')].includes(tab)) {
    const url = './extensions.js';
    const { Extensions } = import.meta.env.DEV ? await import('./Extensions') : await import(/* @vite-ignore */ url);
    return () => <Extensions tab={tab} siteId={siteId} writer={writer} titled={!props.inside} />;
  }
  if ([t('pages.Workspace.themes'), t('pages.Workspace.components'), t('pages.Workspace.navigation')].includes(tab)) {
    const url = './appearance.js';
    const { Appearance } = import.meta.env.DEV ? await import('./Appearance') : await import(/* @vite-ignore */ url);
    return () => <Appearance tab={tab} siteId={siteId} writer={writer} />;
  }
  if (tab === 'Forms') {
    const url = './forms.js';
    const { Forms } = import.meta.env.DEV ? await import('./Forms') : await import(/* @vite-ignore */ url);
    return () => <Forms siteId={siteId} writer={can('publish')} />;
  }
  if (tab === 'Import') {
    const url = './imports.js';
    const { Imports } = import.meta.env.DEV ? await import('../imports/Imports') : await import(/* @vite-ignore */ url);
    return () => <Imports siteId={siteId} />;
  }
  if (tab === 'Collections') {
    const url = './collections.js';
    const { Collections } = import.meta.env.DEV ? await import('../collections/Collections') : await import(/* @vite-ignore */ url);
    return () => <Collections siteId={siteId} />;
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
  const url = './account.js?v=2';
  const { Account } = import.meta.env.DEV ? await import('../auth/Account') : await import(/* @vite-ignore */ url);
  return () => <Account close={() => select(t('pages.Workspace.pages'))} />;
}


/** Screens that show a panel of the editor, which has no title of its own. */
const TITLED = [t('pages.Workspace.ai_settings'), t('pages.Workspace.account')];

function SettingsShell({ tab, select, owner, children }: {
  tab: string; select: (tab: string) => void; owner: boolean; children: ComponentChildren;
}) {
  return <section class="site-settings">
    <header class="settings-heading">
      <h1>{t('pages.Workspace.settings')}</h1>
      {owner && <nav class="settings-tabs" aria-label={t('pages.Workspace.settings')}>
        {Object.entries(SETTINGS_TABS).map(([id, label]) =>
          <button type="button" key={id} aria-current={tab === id ? 'page' : undefined} onClick={() => select(id)}>{id === 'Site settings' ? t('pages.Workspace.site') : label}</button>)}
      </nav>}
    </header>
    {children}
  </section>;
}

export function Workspace(props: Props) {
  const { tab, select } = props;
  const [Panel, setPanel] = useState<ComponentType | null>(null);
  const [failed, fail] = useState(false);
  const settings = Object.hasOwn(SETTINGS_TABS, tab);
  useEffect(() => {
    if (tab === 'Marketplace') return;
    void loadPanel(tab, props).then(panel => setPanel(() => panel), () => fail(true));
  }, [tab, select]);
  if (tab === 'Marketplace') return <Marketplace {...props} />;
  if (settings) {
    const owner = can('manageSettings');
    const inner = !owner && tab !== 'Site settings' ? <p>{t('pages.Workspace.only_owners_can_manage', { tab: tabLabel(tab).toLowerCase() })}</p>
      : Panel ? <Panel />
      : <p>{failed ? t('pages.Workspace.couldnt_load_settings_reload_to') : t('pages.Workspace.loading')}</p>;
    return <SettingsShell tab={tab} select={select} owner={owner}>{inner}</SettingsShell>;
  }
  return <>
    {TITLED.includes(tab) && <h1 class="screen-title">{tabLabel(tab)}</h1>}
    {Panel ? <Panel /> : <p>{failed ? t('pages.Workspace.couldnt_load_settings_reload_to') : t('pages.Workspace.loading')}</p>}
  </>;
}
