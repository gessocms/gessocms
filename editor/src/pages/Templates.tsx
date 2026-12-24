import type { ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import { besideIt, stateLine, tone } from '../publish/standing';
import { can } from '../state/role';
import type { Standing } from '../state/types';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { shortDay } from '../ui/time';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import './page-address.css';
import './templates.css';

export interface Template {
  id: string;
  collection_id: string;
  title: string;
  updated_at: number;
  standing: Standing;
  /** The items of the collection are shown with this one. */
  assigned: boolean;
}
export interface Designed {
  id: string;
  name: string;
  slug: string;
  singular_name: string;
  route: string | null;
  template_page_id: string | null;
}

/** The name of the collection says nothing about one of its items: "every posts". */
export const singularOf = (c: Pick<Designed, 'singular_name'>) => (c.singular_name.trim() || 'item').toLowerCase();
/** A design opens with the tools for layouts. */
const openHref = (id: string) => '?page=' + encodeURIComponent(id) + '#design';

/** Make the first design for the items of a collection. Resolves to its id. */
async function create(collection: Designed, copyOf?: string): Promise<string> {
  const page = await request<{ id: string }>(`/collections/${encodeURIComponent(collection.id)}/templates`, {
    method: 'POST',
    body: copyOf ? { copy_of: copyOf } : {},
  });
  return page.id;
}

const change = (collection: Designed, body: object) =>
  withApproval('manageSchema', null, (headers) =>
    request(`/collections/${encodeURIComponent(collection.id)}`, { method: 'PATCH', body, headers }));

/** Opens the page that every item of a collection is shown with, or starts one. */
export function DesignButton({ collection, class: className }: { collection: Designed; class?: string }) {
  const [asking, ask] = useState(false);
  const one = singularOf(collection);
  if (collection.template_page_id) return <a class={className} href={openHref(collection.template_page_id)}>Edit the {one} page design</a>;
  if (!can('manageSchema')) return null;
  return (
    <>
      <button type="button" class={className} onClick={() => ask(true)}>Design the {one} page</button>
      {asking && <Start collection={collection} close={() => ask(false)} />}
    </>
  );
}

/** Items need an address before anybody can open their pages, so both are settled at once. */
function Start({ collection, close }: { collection: Designed; close: () => void }) {
  const [route, setRoute] = useState(collection.route ?? collection.slug);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(route !== (collection.route ?? collection.slug));
  const one = singularOf(collection);
  const dismiss = () => {
    if (!busy && mayClose()) close();
  };
  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      const path = route.trim().replace(/^\/+|\/+$/g, '');
      if (path !== (collection.route ?? '') && !(await change(collection, { route: path || null }))) return wait(false);
      const id = await create(collection);
      done();
      location.assign(openHref(id));
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }
  return (
    <Dialog title={`Design the ${one} page`} class="address-form" onDismiss={dismiss}>
      <form onSubmit={submit}>
        <p>One design shows every {one}. It starts with the fields you have, and you can change it like any page.</p>
        <label>
          Address of every {one}
          <span class="address-path">
            <span aria-hidden="true">/</span>
            <Input value={route} maxLength={120} autoCapitalize="none" spellcheck={false} disabled={busy}
              onInput={(e) => setRoute(e.currentTarget.value)} {...errors.at('route', 'route-note')} />
            <span aria-hidden="true">/name/</span>
          </span>
        </label>
        {errors.note('route')}
        <p id="route-note">The last part is the address of each {one}.</p>
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={busy || !route.trim()}>{busy ? 'Creating…' : 'Start designing'}</Button>
        </div>
      </form>
    </Dialog>
  );
}


/** The designs of every collection of the site, apart from its pages. */
export function Templates({ siteId, Thumbnail }: { siteId: string; Thumbnail: ComponentType<{ page: { id: string } }> }) {
  const [state, setState] = useState<{ collections: Designed[]; templates: Template[] }>();
  const [failed, fail] = useState(false);
  const [turn, reload] = useState(0);
  const designer = can('manageSchema');
  useEffect(() => {
    const wait = new AbortController();
    const site = `/sites/${encodeURIComponent(siteId)}`;
    fail(false);
    Promise.all([
      request<{ collections: Designed[] }>(site + '/collections', { signal: wait.signal }),
      request<{ templates: Template[] }>(site + '/templates', { signal: wait.signal }),
    ]).then(([{ collections }, { templates }]) => setState({ collections, templates }), () => !wait.signal.aborted && fail(true));
    return () => wait.abort();
  }, [siteId, turn]);

  if (failed) {
    return <section class="item-designs" aria-label="Item templates"><h2>Item templates</h2>
      <p role="alert">Couldn’t load the item templates. <button type="button" class="quiet" onClick={() => reload(turn + 1)}>Try again</button></p></section>;
  }
  if (!state?.collections.length) return null;
  const rows = state.collections.map((collection) => ({ collection, designs: state.templates.filter((t) => t.collection_id === collection.id) }));
  if (!designer && !state.templates.length) return null;
  return (
    <section class="item-designs" aria-labelledby="item-designs">
      <h2 id="item-designs">Item templates</h2>
      <p>One design for every item of a collection. These have no address of their own.</p>
      <div class="page-cards">
        {rows.flatMap(({ collection, designs }) => designs.map((design) => (
          <article class="page-card" key={design.id}>
            <a href={openHref(design.id)}>
              <Thumbnail page={design} />
              <div class="card-meta">
                <span class={'state ' + tone(design.standing)}>{stateLine(design.standing)}</span>
                {besideIt(design.standing).map((label) => <span class="state beside" key={label}>{label}</span>)}
                <strong>{design.title}</strong>
                <small>{collection.name}{design.assigned ? collection.route ? ` · /${collection.route}/…` : ' · no address yet' : ' · not in use'}</small>
              </div>
            </a>
            <div class="card-actions">
              <time dateTime={new Date(design.updated_at).toISOString()}>Edited {shortDay(design.updated_at)}</time>
              {designer && <Actions collection={collection} design={design} done={() => reload(turn + 1)} />}
            </div>
          </article>
        )))}
        {designer && rows.filter((r) => !r.designs.length).map(({ collection }) => (
          <div class="page-card no-design" key={collection.id}>
            <div>
              <p>Items of “{collection.name}” {collection.route ? 'use the built-in layout.' : 'have no page of their own yet.'}</p>
              <DesignButton collection={{ ...collection, template_page_id: null }} class="g-button g-button--secondary" />
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}

function Actions({ collection, design, done }: { collection: Designed; design: Template; done: () => void }) {
  const [failed, fail] = useState('');
  const [busy, wait] = useState(false);
  const [removing, remove] = useState(false);
  const run = async (act: () => Promise<unknown>) => {
    if (busy) return;
    wait(true);
    fail('');
    try {
      await act();
      done();
    } catch (cause) {
      fail(cause instanceof Error ? cause.message : 'That didn’t work. Try again.');
    }
    wait(false);
  };
  return (
    <>
      {!design.assigned && <button type="button" disabled={busy} aria-label={`Use ${design.title}`} onClick={() => void run(() => change(collection, { template_page_id: design.id }))}>Use this</button>}
      <button type="button" disabled={busy} aria-label={`Duplicate ${design.title}`} onClick={() => void run(() => create(collection, design.id))}>Duplicate</button>
      {!design.assigned && <button type="button" disabled={busy} aria-label={`Delete ${design.title}`} onClick={() => remove(true)}>Delete</button>}
      {failed && <p role="alert">{failed}</p>}
      {removing && (
        <Dialog title="Move to trash" class="address-form" onDismiss={() => remove(false)}>
          <p>No item is shown with “{design.title}”. You can restore it from the trash in the Content panel of any page.</p>
          <div class="confirm-actions">
            <Button onClick={() => remove(false)}>Cancel</Button>
            <Button variant="danger" onClick={() => { remove(false); void run(() => request(`/pages/${encodeURIComponent(design.id)}`, { method: 'DELETE' })); }}>Move to trash</Button>
          </div>
        </Dialog>
      )}
    </>
  );
}
