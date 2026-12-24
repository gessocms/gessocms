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
import { SETTINGS_TABS } from './settingsTabs';

type Props = SiteTools & {
  writer: boolean; tab: string; select: (tab: string) => void;
  /** Shown inside another screen, which has the title. */
  inside?: boolean;
};
type Product = { id: string; name: string; detail: string; layout?: boolean };
const layouts: Product[] = [
  { id: 'landing', name: 'Landing page', detail: 'Headline, introduction and call to action', layout: true },
  { id: 'article', name: 'Article', detail: 'A starting point for long-form writing', layout: true },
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
      errors.fail(!(cause instanceof RequestError) ? new Error('Connection interrupted. Check your changes before retrying.')
        : cause.status === 409 && cause.code !== 'other_account' ? fieldProblem('name', 'That collection already exists. Choose a different name.')
        : cause);
    } finally { wait(false); }
  };
  return <form class="name-form" onSubmit={submit}>
    {!saved && <>
      <label>Collection name
        <Input required disabled={busy} value={name} onInput={e => { errors.clear(); setName(e.currentTarget.value); }}
          {...errors.at('name')} />
        {errors.note('name')}
      </label>
      <Button variant="primary" type="submit" disabled={busy || !name.trim()}>{busy ? 'Saving…' : 'Install kit'}</Button>
    </>}
    {errors.rest()}
    {saved && <p role="status">{saved.name} installed. <a class="g-button g-button--ghost" href={'?collection=' + encodeURIComponent(saved.id)} onClick={follow}>Open {saved.name} →</a></p>}
  </form>;
}

function Marketplace(props: Props) {
  const [filter, choose] = useState('All');
  const [active, open] = useState('');
  const [kits, setKits] = useState<Product[]>([]);
  const [failed, fail] = useState(false);
  useEffect(() => {
    void request<{ kits: (Product & { description: string })[] }>('/kits').then(
      found => setKits(found.kits.map(({ id, name, description }) => ({ id, name, detail: description }))), () => fail(true));
  }, []);
  const catalog = [...layouts, ...kits];
  return <>
    <h1>Marketplace</h1>
    <p>Bundled by Gesso. Start a draft or add a collection with predefined fields.</p>
    <div class="catalog-filter">
      {['All', 'Page layouts', 'Collection kits', 'Plugins'].map(label =>
        <button key={label} aria-pressed={filter === label} onClick={() => choose(label)}>{label}</button>)}
    </div>
    {filter === 'Plugins' ? <Workspace {...props} tab="Plugins" inside /> : <div class="catalog">
      {catalog.filter(item => filter === 'All' || Boolean(item.layout) === (filter === 'Page layouts')).map(item =>
        <article key={item.id}>
          <div aria-hidden="true" class={'cover cover-' + item.id}>{item.layout ? item.id === 'article' ? 'Aa' : '↗' : <i />}</div>
          <small>{item.layout ? 'Page layout' : 'Collection kit'}</small>
          <h2>{item.name}</h2><p>{item.detail}</p>
          {props.writer && (item.layout ?
            <Button variant="primary" onClick={() => props.useLayout(item.id)}>Use layout</Button> :
            can('manageSchema') && <Button variant="primary" aria-expanded={active === item.id} onClick={() => open(active === item.id ? '' : item.id)}>
              {active === item.id ? 'Close' : 'Set up kit'}
            </Button>)}
          {active === item.id && <KitForm {...props} kit={item} />}
        </article>)}
      {failed && filter !== 'Page layouts' && <p role="alert">Couldn’t load the collection kits. <a href="">Reload</a></p>}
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
  if (['Plugins','Integrations'].includes(tab)) {
    const url = './extensions.js';
    const { Extensions } = import.meta.env.DEV ? await import('./Extensions') : await import(/* @vite-ignore */ url);
    return () => <Extensions tab={tab} siteId={siteId} writer={writer} titled={!props.inside} />;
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
  if (tab === 'AI apps') {
    const url = './connect.js';
    const { Connect } = import.meta.env.DEV ? await import('../connect/Connect') : await import(/* @vite-ignore */ url);
    return () => <Connect />;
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
  const url = './account.js?v=2';
  const { Account } = import.meta.env.DEV ? await import('../auth/Account') : await import(/* @vite-ignore */ url);
  return () => <Account close={() => select('Pages')} />;
}


/** Screens that show a panel of the editor, which has no title of its own. */
const TITLED = ['AI settings', 'Account'];

function SettingsShell({ tab, select, owner, children }: {
  tab: string; select: (tab: string) => void; owner: boolean; children: ComponentChildren;
}) {
  return <section class="site-settings">
    <header class="settings-heading">
      <h1>Settings</h1>
      {owner && <nav class="settings-tabs" aria-label="Settings">
        {SETTINGS_TABS.map(([id, label]) =>
          <button type="button" key={id} aria-current={tab === id ? 'page' : undefined} onClick={() => select(id)}>{label}</button>)}
      </nav>}
    </header>
    {children}
  </section>;
}

export function Workspace(props: Props) {
  const { tab, select } = props;
  const [Panel, setPanel] = useState<ComponentType | null>(null);
  const [failed, fail] = useState(false);
  const settings = SETTINGS_TABS.some(([id]) => id === tab);
  useEffect(() => {
    if (tab === 'Marketplace') return;
    void loadPanel(tab, props).then(panel => setPanel(() => panel), () => fail(true));
  }, [tab, select]);
  if (tab === 'Marketplace') return <Marketplace {...props} />;
  if (settings) {
    const owner = can('manageSettings');
    const inner = !owner && tab !== 'Site settings' ? <p>Only owners can manage {tab.toLowerCase()}.</p>
      : Panel ? <Panel />
      : <p>{failed ? 'Couldn’t load settings. Reload to try again.' : 'Loading…'}</p>;
    return <SettingsShell tab={tab} select={select} owner={owner}>{inner}</SettingsShell>;
  }
  return <>
    {TITLED.includes(tab) && <h1 class="screen-title">{tab}</h1>}
    {Panel ? <Panel /> : <p>{failed ? 'Couldn’t load settings. Reload to try again.' : 'Loading…'}</p>}
  </>;
}
