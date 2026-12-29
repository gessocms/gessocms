import type { ComponentType } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { request } from '../api/request';
import { besideIt, stateLine, tone } from '../publish/standing';
import { can } from '../state/role';
import type { Standing } from '../state/types';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { shortDay } from '../ui/time';
import { Empty, Skeleton } from '../ui/kit';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import './page-address.css';
import './templates.css';
import { Icon, MORE } from '../collections/Icon';
import { Menu } from '../ui/Menu';
import { LoadError, Problem, startAgain, useScreen } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { t } from '../words';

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
  site_id: string;
  name: string;
  slug: string;
  singular_name: string;
  route: string | null;
  template_page_id: string | null;
}

/** The name of the collection says nothing about one of its items: "every posts". */
export const singularOf = (c: Pick<Designed, 'singular_name'>) => (c.singular_name.trim() || t('collections.model.item')).toLowerCase();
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
  withApproval('manageSchema', { siteId: collection.site_id, kind: 'collection.update', targetId: collection.id, change: body }, (headers) =>
    request(`/collections/${encodeURIComponent(collection.id)}`, { method: 'PATCH', body, headers }));

/** Opens the page that every item of a collection is shown with, or starts one. */
export function DesignButton({ collection, class: className }: { collection: Designed; class?: string }) {
  const [asking, ask] = useState(false);
  const one = singularOf(collection);
  if (collection.template_page_id) return <a class={className} href={openHref(collection.template_page_id)}>{t('pages.Templates.edit_the_page_design', { one })}</a>;
  if (!can('manageSchema')) return null;
  return (
    <>
      <button type="button" class={className} onClick={() => ask(true)}>{t('pages.Templates.design_the_page', { one })}</button>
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
    <Dialog title={t('pages.Templates.design_the_page', { one })} class="address-form" onDismiss={dismiss}>
      <form onSubmit={submit}>
        <p>{t('pages.Templates.one_design_shows_every_it', { one })}</p>
        <label>
          {t('pages.Templates.address_of_every', { one })}
          <span class="address-path">
            <span aria-hidden="true">/</span>
            <Input value={route} maxLength={120} autoCapitalize="none" spellcheck={false} disabled={busy}
              onInput={(e) => setRoute(e.currentTarget.value)} {...errors.at('route', 'route-note')} />
            <span aria-hidden="true">/name/</span>
          </span>
        </label>
        {errors.note('route')}
        <p id="route-note">{t('pages.Templates.the_last_part_is_the', { one })}</p>
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>{t('pages.Templates.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !route.trim()}>{busy ? t('pages.Templates.creating') : t('pages.Templates.start_designing')}</Button>
        </div>
      </form>
    </Dialog>
  );
}


const loadSaved = () => {
  const url = './savedTemplates.js';
  return (import.meta.env.DEV ? import('./SavedTemplates') : (import(/* @vite-ignore */ url) as Promise<typeof import('./SavedTemplates')>)).then((mod) => mod.SavedTemplates);
};
/** The pages somebody saved to start others from. */
function Saved({ siteId }: { siteId: string }) {
  const { screen: List, failed } = useScreen(loadSaved);
  if (List) return <List siteId={siteId} />;
  return failed ? <LoadError retry={startAgain}>{t('pages.SavedTemplates.couldnt_load')}</LoadError> : null;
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

  const waits = failed ? <LoadError retry={() => reload(turn + 1)}>{t('pages.Templates.couldnt_load_the_item_templates')}</LoadError>
    : !state ? <Skeleton rows label={t('pages.frame.opening')} />
    : (!state.collections.length || (!designer && !state.templates.length)) && <Empty title={t('pages.Templates.none_yet')} />;
  const saved = can('design') && <Saved siteId={siteId} />;
  if (waits || !state) return <Screen>{waits}{!failed && state && saved}</Screen>;
  const rows = state.collections.map((collection) => ({ collection, designs: state.templates.filter((t) => t.collection_id === collection.id) }));
  return (
    <Screen class="item-designs" about={t('pages.Templates.one_design_for_every_item')}>
      <div class="page-cards">
        {rows.flatMap(({ collection, designs }) => designs.map((design) => (
          <article class="page-card" key={design.id}>
            <a href={openHref(design.id)}>
              <Thumbnail page={design} />
              <span class="card-meta">
                <strong>{design.title}</strong>
                <span class="card-state">
                  <span class={'state ' + tone(design.standing)}>{stateLine(design.standing)}</span>
                  {besideIt(design.standing).map((label) => <span class="state beside" key={label}>{label}</span>)}
                </span>
                <small>{collection.name}{design.assigned ? collection.route ? ` · /${collection.route}/…` : t('pages.Templates.no_address_yet') : t('pages.Templates.not_in_use')}</small>
                <time dateTime={new Date(design.updated_at).toISOString()}>{t('pages.Templates.edited', { updated_at: shortDay(design.updated_at) })}</time>
              </span>
            </a>
            {designer && <Actions collection={collection} design={design} done={() => reload(turn + 1)} />}
          </article>
        )))}
        {designer && rows.filter((r) => !r.designs.length).map(({ collection }) => (
          <div class="page-card no-design" key={collection.id}>
            <div>
              <p>{t('pages.Templates.items_of', { name: collection.name })} {collection.route ? t('pages.Templates.use_the_built_in_layout') : t('pages.Templates.have_no_page_of_their')}</p>
              <DesignButton collection={{ ...collection, template_page_id: null }} class="g-button g-button--secondary" />
            </div>
          </div>
        ))}
      </div>
      {saved}
    </Screen>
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
      fail(messageOf(cause));
    }
    wait(false);
  };
  return (
    <>
      <Menu class="g-close card-menu" aria-label={t('collections.ItemList.more_for', { name: design.title })} label={<Icon path={MORE} size={18} />}>
        {!design.assigned && <button type="button" disabled={busy} onClick={() => void run(() => change(collection, { template_page_id: design.id }))}>{t('pages.Templates.use_this')}</button>}
        <button type="button" disabled={busy} onClick={() => void run(() => create(collection, design.id))}>{t('pages.Templates.duplicate_2')}</button>
        {!design.assigned && <button type="button" class="danger" disabled={busy} onClick={() => remove(true)}>{t('pages.Templates.delete_2')}</button>}
      </Menu>
      {failed && <Problem>{failed}</Problem>}
      {removing && (
        <Dialog title={t('pages.Templates.move_to_trash')} class="address-form" onDismiss={() => remove(false)}>
          <p>{t('pages.Templates.no_item_is_shown_with', { title: design.title })}</p>
          <div class="confirm-actions">
            <Button onClick={() => remove(false)}>{t('pages.Templates.cancel')}</Button>
            <Button variant="danger" onClick={() => { remove(false); void run(() => request(`/pages/${encodeURIComponent(design.id)}`, { method: 'DELETE' })); }}>{t('pages.Templates.move_to_trash')}</Button>
          </div>
        </Dialog>
      )}
    </>
  );
}
