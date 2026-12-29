import { useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { can, everywhere } from '../state/role';
import { messageOf } from '../api/message';
import { Button, Dialog } from '../ui/controls';
import { LoadError, Problem, useLoaded } from '../ui/loaded';
import { Empty, Skeleton } from '../ui/kit';
import { Menu } from '../ui/Menu';
import { Screen } from '../ui/Screen';
import { follow, go } from '../ui/route';
import { collectionsChanged, deleteCollection, duplicateCollection, listCollections, orderCollections } from './api';
import { DOWN, Icon, MORE, PLUS, UP } from './Icon';
import { newItemUrl } from './newItem';
import { collectionUrl, lower, singular, type Collection } from './model';
import { Kits, NewCollection } from './NewCollection';
import { announce } from '../ui/notice';
import { t } from '../words';

const count = (n: number, one: string, many: string) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

function Tools({ siteId, all, collection, set, reload }: {
  siteId: string;
  all: Collection[];
  collection: Collection;
  set: (next: Collection[]) => void;
  reload: () => void;
}) {
  const [removing, remove] = useState(false);
  const at = all.indexOf(collection);
  async function move(by: number) {
    const next = all.filter((c) => c !== collection);
    next.splice(at + by, 0, collection);
    set(next);
    try {
      await orderCollections(siteId, next.map((c) => c.id));
      collectionsChanged();
    } catch (cause) {
      announce(messageOf(cause));
      reload();
    }
  }
  async function duplicate() {
    try {
      const copy = await duplicateCollection(collection.id);
      collectionsChanged();
      reload();
      announce(t('collections.Home.has_the_same_fields_and', { name: copy.name }));
    } catch (cause) {
      announce(messageOf(cause));
    }
  }
  return (
    <>
      <Menu label={<Icon path={MORE} />} variant="ghost" aria-label={t('collections.Home.more_for', { name: collection.name })}>
        <a href={collectionUrl(collection.id, 'fields')} onClick={follow}>{t('collections.Home.edit_fields')}</a>
        <a href={collectionUrl(collection.id, 'settings')} onClick={follow}>{t('collections.Home.settings')}</a>
        <button type="button" onClick={() => void duplicate()}>{t('collections.Home.duplicate_without_items')}</button>
        <hr />
        <button type="button" disabled={at === 0} onClick={() => void move(-1)}><Icon path={UP} /> {t('collections.Home.move_up')}</button>
        <button type="button" disabled={at === all.length - 1} onClick={() => void move(1)}><Icon path={DOWN} /> {t('collections.Home.move_down')}</button>
        <hr />
        <button type="button" class="danger" onClick={() => remove(true)}>{t('collections.Home.delete')}</button>
      </Menu>
      {removing && (
        <DeleteCollection
          collection={collection}
          close={() => remove(false)}
          done={() => {
            remove(false);
            reload();
          }}
        />
      )}
    </>
  );
}

export function DeleteCollection({ collection, close, done }: { collection: Collection; close: () => void; done: () => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const { name, items, live } = collection;
  async function remove() {
    wait(true);
    fail('');
    try {
      const change = { siteId: collection.site_id, kind: 'collection.delete' as const, targetId: collection.id };
      const gone = await withApproval('manageSchema', change, (extra) => deleteCollection(collection.id, extra).then(() => true));
      if (!gone) return close();
      collectionsChanged();
      announce(t('collections.Home.was_deleted', { name }));
      done();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={t('collections.Home.delete_2', { name })} onDismiss={() => busy || close()}>
      <p>
        {items
          ? t('collections.Home.this_deletes_for_good_it', { items: count(items, t('collections.Home.item'), t('collections.Home.items')), value: live ? t('collections.Home.and_takes_off_the_site', { live: count(live, t('collections.Home.page'), t('collections.Home.pages')) }) : '' })
          : t('collections.Home.the_collection_has_no_items')}
      </p>
      {error && <Problem>{error}</Problem>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>{t('collections.Home.keep_it')}</Button>
        <Button variant="danger" disabled={busy} onClick={() => void remove()}>
          {items ? t('collections.Home.delete_and', { name, items: count(items, t('collections.Home.item'), t('collections.Home.items')) }) : t('collections.Home.delete_3', { name })}
        </Button>
      </div>
    </Dialog>
  );
}

/** Every collection with its tools, or only `more`, the ones without an entry in the menu. */
export function Home({ siteId, more }: { siteId: string; more?: Collection[] }) {
  const found = useLoaded((signal) => listCollections(siteId, signal), [siteId]);
  const [making, make] = useState<string>();
  const { value, error, reload, set } = found;
  const all = more ?? value;
  const designer = can('manageSchema') && !more;
  const writer = can('edit');
  return (
    <Screen class="collections-home" title={more ? t('pages.menu.more') : undefined} about={!more && t('collections.Home.posts_products_people_content_that')} actions={designer && !!all?.length && <>
      {!can('manageSettings') && everywhere() && <a class="g-button g-button--ghost" href="?tab=Import" onClick={follow}>{t('pages.settingsTabs.import')}</a>}
      <Button variant="primary" onClick={() => make('')}>
        <Icon path={PLUS} /> {t('collections.Home.new_collection')}
      </Button>
    </>}>
      {error && !more && <LoadError retry={reload}>{t('collections.Home.couldnt_load_the_collections')}</LoadError>}
      {!all && !error && <Skeleton rows label={t('collections.Home.loading_collections')} />}
      {all && !all.length && (designer ? (
        <div class="collections-empty">
          <h2>{t('collections.Home.what_do_you_want_to')}</h2>
          <p>{t('collections.Home.start_with_a_template_and')}</p>
          <Kits choose={make} />
        </div>
      ) : <Empty title={more ? t('collections.Home.nothing_more') : t('collections.Home.there_are_no_collections_yet')} />)}
      {!!all?.length && (
        <ul class="collection-list">
          {all.map((c) => (
            <li key={c.id}>
              <a class="collection-open" href={collectionUrl(c.id)} onClick={follow}>
                <strong>{c.name}</strong>
                <span class="collection-about">
                  {c.description || c.fields.slice(0, 5).map((f) => f.name).join(', ')}
                </span>
              </a>
              <span class="collection-facts">
                <span>{count(c.items, t('collections.Home.item'), t('collections.Home.items'))}</span>
                <span>{c.live ? t('collections.Home.live', { live: c.live.toLocaleString() }) : t('collections.Home.none_live')}</span>
                {c.route && <span class="route">/{c.route}/</span>}
              </span>
              {writer && (
                <Button aria-label={t('collections.Home.new', { c: lower(singular(c)) })} onClick={() => go(newItemUrl(c.id))}>
                  <Icon path={PLUS} /> {t('collections.Home.new_2')}
                </Button>
              )}
              {designer && <Tools siteId={siteId} all={all} collection={c} set={set} reload={reload} />}
            </li>
          ))}
        </ul>
      )}
      {making !== undefined && (
        <NewCollection siteId={siteId} kit={making} known={all ?? []} close={() => make(undefined)} />
      )}
    </Screen>
  );
}
