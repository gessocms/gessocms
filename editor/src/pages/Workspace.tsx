import { Button, Input } from '../ui/controls';
import type { ComponentChildren, ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { headers } from './api';
import type { SiteTools } from './Library';

type Props = SiteTools & { writer: boolean; tab: string; select: (tab: string) => void };
const catalog = [
  { id: 'landing', name: 'Landing page', detail: 'Headline, introduction and call to action', layout: true },
  { id: 'article', name: 'Article', detail: 'A starting point for long-form writing', layout: true },
  { id: 'journal', name: 'Journal', detail: 'Title, author, excerpt and body' },
  { id: 'portfolio', name: 'Projects', detail: 'Title, client, year, description and website' },
  { id: 'directory', name: 'People', detail: 'Title, role, location and biography' },
];

function NameForm({ site, rename, select, kit }: Props & { kit?: typeof catalog[number] }) {
  const [name, setName] = useState(kit?.name ?? site.name);
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const [saved, save] = useState('');
  const submit = async (event: Event) => {
    event.preventDefault();
    if (busy || !name.trim()) return;
    wait(true);
    fail('');
    save('');
    try {
      const res = await fetch('/api/editor/sites/' + encodeURIComponent(site.id) + (kit ? '/collections' : ''), {
        method: kit ? 'POST' : 'PATCH',
        headers: headers(document.cookie),
        body: JSON.stringify({ name: name.trim(), kit: kit?.id }),
      });
      if (res.status === 409) return fail('That collection already exists. Choose a different name.');
      if (res.status === 403) return fail('You don’t have permission to make this change.');
      if (!res.ok) return fail('Couldn’t save. Check the name and try again.');
      const result = await res.json();
      if (!kit) rename(result.name);
      save(kit ? name.trim() + ' installed.' : 'Site name saved.');
    } catch {
      fail('Connection interrupted. Check your changes before retrying.');
    } finally { wait(false); }
  };
  return <form class="name-form" onSubmit={submit}>
    {!(saved && kit) && <>
      <label>{kit ? 'Collection name' : 'Site name'}
        <Input required disabled={busy} value={name} onInput={e => { save(''); fail(''); setName(e.currentTarget.value); }} />
      </label>
      <Button variant="primary" type="submit" disabled={busy || !name.trim() || (!kit && name.trim() === site.name)}>
        {busy ? 'Saving…' : kit ? 'Install kit' : 'Save changes'}
      </Button>
    </>}
    {error && <p role="alert">{error}</p>}
    {saved && <p role="status">{saved} {kit && <Button variant="ghost" onClick={() => select('Collections')}>View collections →</Button>}</p>}
  </form>;
}

function Marketplace(props: Props) {
  const [filter, choose] = useState('All');
  const [active, open] = useState('');
  return <>
    <p>Bundled by Gesso. Start a draft or add a collection with predefined fields.</p>
    <div class="catalog-filter">
      {['All', 'Page layouts', 'Collection kits', 'Plugins'].map(label =>
        <button key={label} aria-pressed={filter === label} onClick={() => choose(label)}>{label}</button>)}
    </div>
    {filter === 'Plugins' ? <Workspace {...props} tab="Plugins" /> : <div class="catalog">
      {catalog.filter(item => filter === 'All' || Boolean(item.layout) === (filter === 'Page layouts')).map(item =>
        <article key={item.id}>
          <div aria-hidden="true" class={'cover cover-' + item.id}>{item.layout ? item.id === 'article' ? 'Aa' : '↗' : <i />}</div>
          <small>{item.layout ? 'Page layout' : 'Collection kit'}</small>
          <h2>{item.name}</h2><p>{item.detail}</p>
          {props.writer && (item.layout ?
            <Button variant="primary" onClick={() => props.useLayout(item.id)}>Use layout</Button> :
            <Button variant="primary" aria-expanded={active === item.id} onClick={() => open(active === item.id ? '' : item.id)}>
              {active === item.id ? 'Close' : 'Set up kit'}
            </Button>)}
          {active === item.id && <NameForm {...props} kit={item} />}
        </article>)}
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
    return () => <Forms siteId={siteId} writer={writer} />;
  }
  if (tab === 'Collections') {
    const url = './content.js';
    const { ContentPanel } = import.meta.env.DEV ? await import('../panels/content/ContentPanel') : await import(/* @vite-ignore */ url);
    return () => <ContentPanel collectionsOnly />;
  }
  if (tab === 'AI settings') {
    const url = './ai.js';
    const { AiPanel } = import.meta.env.DEV ? await import('../panels/ai/AiPanel') : await import(/* @vite-ignore */ url);
    return () => <AiPanel settingsOnly />;
  }
  if (tab === 'Webhooks') {
    const url = './webhooks.js';
    const { Webhooks } = import.meta.env.DEV ? await import('./Webhooks') : await import(/* @vite-ignore */ url);
    return () => <Webhooks />;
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

function ExportZip() {
  return <>
    <h2>Static site</h2>
    <p>Download the HTML Gesso serves at the public origin after you publish.</p>
    <a class="g-button" href="/api/editor/export.zip">Download static site (.zip)</a>
  </>;
}

function SitePanel(props: Props) {
  const owner = globalThis.__gesso?.role === 'owner';
  const [Deploy, setDeploy] = useState<typeof import('./Deploy').Deploy | null>(null);
  useEffect(() => {
    if (!owner) return;
    const url = './deploy.js';
    void (import.meta.env.DEV ? import('./Deploy') : import(/* @vite-ignore */ url))
      .then(mod => setDeploy(() => mod.Deploy));
  }, [owner]);
  return <>
    {owner ? <NameForm {...props} /> : <p>{props.site.name} · Only owners can rename this site.</p>}
    <dl><dt>Domain</dt><dd>{props.site.domain || 'No custom domain'}</dd><dt>Site ID</dt><dd>{props.site.id}</dd></dl>
    {props.writer && <ExportZip />}
    {owner && (Deploy ? <Deploy /> : <p role="status">Opening deploy settings…</p>)}
  </>;
}

const SETTINGS = ['Site settings', 'Webhooks', 'Backups'];

function SettingsShell({ tab, select, owner, children }: {
  tab: string; select: (tab: string) => void; owner: boolean; children: ComponentChildren;
}) {
  const items = owner
    ? [['Site settings', 'Site'], ['Webhooks', 'Webhooks'], ['Backups', 'Backups']]
    : [['Site settings', 'Site']];
  return <section class="site-settings">
    <header class="settings-heading">
      <h1>Settings</h1>
      {owner && <nav class="settings-tabs" aria-label="Settings">
        {items.map(([id, label]) =>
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
  const settings = SETTINGS.includes(tab);
  useEffect(() => {
    if (tab === 'Marketplace' || tab === 'Site settings') return;
    void loadPanel(tab, props).then(panel => setPanel(() => panel), () => fail(true));
  }, [tab, select]);
  if (tab === 'Marketplace') return <Marketplace {...props} />;
  if (settings) {
    const owner = globalThis.__gesso?.role === 'owner';
    const inner = tab === 'Site settings' ? <SitePanel {...props} />
      : !owner ? <p>Only owners can manage {tab.toLowerCase()}.</p>
      : Panel ? <Panel />
      : <p>{failed ? 'Couldn’t load settings. Reload to try again.' : 'Loading…'}</p>;
    return <SettingsShell tab={tab} select={select} owner={owner}>{inner}</SettingsShell>;
  }
  return Panel ? <Panel /> : <p>{failed ? 'Couldn’t load settings. Reload to try again.' : 'Loading…'}</p>;
}
