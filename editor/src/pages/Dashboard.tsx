import { useEffect, useState } from 'preact/hooks';
import type { ComponentChildren } from 'preact';
import { canEdit } from '../state/role';
import { postCreate } from './api';
import { PageActions } from './entry';
import { titleError } from './flow';

const starters = [
  { id: 'landing', name: 'Landing page', detail: 'A headline, introduction and call to action.' },
  { id: 'blog', name: 'Blog', detail: 'A journal with a ready-to-use Posts collection.' },
  { id: 'blank', name: 'Blank page', detail: 'Just a heading. Build the rest your way.' },
];

function FirstSite() {
  const [name, setName] = useState('');
  const [selected, select] = useState('landing');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const create = async (e: Event) => {
    e.preventDefault();
    if (busy) return;
    const invalid = titleError(name);
    if (invalid) return setError(invalid.replace('Title', 'Site name'));
    setBusy(true);
    setError('');
    try {
      const page = await postCreate(name.trim(), '', undefined, document.cookie, fetch, globalThis.__gesso!.isNode, selected);
      location.assign('?page=' + encodeURIComponent(page.id));
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Couldn’t create your site.');
      setBusy(false);
    }
  };
  return (
    <form onSubmit={create}>
      <h1>Create your first site</h1>
      <p>Start with a draft. You decide when to publish.</p>
      <label class="site-name">Site name
        <input required disabled={busy} value={name} placeholder="e.g. North Studio" onInput={e => setName(e.currentTarget.value)} />
      </label>
      <fieldset disabled={busy}>
        <legend>Choose a starting point</legend>
        <div class="starters">
          {starters.map(s => (
            <label key={s.id} class={'starter ' + s.id}>
              <input type="radio" name="starter" checked={selected === s.id} onChange={() => select(s.id)} />
              <span class="sample" aria-hidden="true">
                <span><b>{name.trim() || 'North Studio'}</b><i /><i /><i /></span>
              </span>
              <strong>{s.name}</strong>
              <small>{s.detail}</small>
            </label>
          ))}
        </div>
      </fieldset>
      {error && <p role="alert">{error}</p>}
      <footer>
        <span>Next, edit your homepage and choose <b>Publish</b> when it’s ready.</span>
        <button disabled={busy} type="submit">{busy ? 'Creating…' : 'Create site'} <span aria-hidden="true">→</span></button>
      </footer>
    </form>
  );
}

interface Summary { id: string; name: string; slug: string; updatedAt: number }
interface Listing { pages: Summary[]; next?: string }

async function list(after = ''): Promise<Listing> {
  const res = await fetch('/api/editor/pages' + (after ? '?after=' + encodeURIComponent(after) : ''));
  if (!res.ok) throw new Error();
  const data = await res.json();
  if (!Array.isArray(data.pages)) throw new Error();
  return data;
}

export function Dashboard({ media }: { media: ComponentChildren }) {
  const [data, setData] = useState<Listing>();
  const [site, setSite] = useState('');
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [filter, setFilter] = useState('');
  useEffect(() => {
    void Promise.all([list(), fetch('/api/editor/sites').then(r => r.json())])
      .then(([result, body]) => {
        if (!Array.isArray(body.sites)) throw new Error();
        setSite(body.sites[0]?.name || '');
        setData(result);
      }).catch(() => setFailed(true));
  }, []);
  const more = async () => {
    if (!data?.next || busy) return;
    setBusy(true);
    setFailed(false);
    try {
      const batch = await list(data.next);
      setData({ pages: data.pages.concat(batch.pages), next: batch.next });
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };
  const firstSite = data && !site && !data.pages.length && canEdit();
  const query = filter.toLowerCase().trim();
  const pages = data?.pages.filter(p => (p.name + ' /' + p.slug).toLowerCase().includes(query));
  return (
    <div class="dashboard">
      <header class={firstSite ? "dash-bar onboarding" : "dash-bar"}>
        <span class="wordmark">gesso<i /></span>
        {media}
        <PageActions dashboard />
      </header>
      <main>
        {failed && <p role="alert">Couldn’t load pages. <a href="">Reload</a></p>}
        {!data ? !failed && <p role="status">Loading pages…</p> :
          firstSite ? <FirstSite /> : <>
            <h1>{site || 'Dashboard'}</h1>
            <div class="page-tools">
              <h2>Pages</h2>
              <input type="search" aria-label="Search pages" placeholder="Search pages" value={filter}
                onInput={e => setFilter(e.currentTarget.value)} />
            </div>
            {pages?.map(p => (
              <a key={p.id} class="page-row" href={'?page=' + encodeURIComponent(p.id)}>
                <span><strong>{p.name}</strong><small>/{p.slug}</small></span>
                <time>Edited {new Date(p.updatedAt).toLocaleDateString()}</time>
                <span aria-hidden="true">→</span>
              </a>
            ))}
            {!pages?.length && <p>{query ? 'No matching pages.' : canEdit() ? 'Choose New page to get started.' : 'No pages yet.'}</p>}
            {data.next && <button class="account-trigger" disabled={busy} onClick={more}>Load more pages</button>}
          </>}
      </main>
    </div>
  );
}
