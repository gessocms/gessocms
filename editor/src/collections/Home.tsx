import { useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { messageOf } from '../api/request';
import { Button, Dialog } from '../ui/controls';
import { LoadError, useLoaded } from '../ui/loaded';
import { Menu } from '../ui/Menu';
import { follow, go } from '../ui/route';
import { collectionsChanged, deleteCollection, duplicateCollection, listCollections, orderCollections } from './api';
import { DOWN, Icon, MORE, PLUS, UP } from './Icon';
import { newItemId } from './ids';
import { collectionUrl, lower, singular, type Collection } from './model';
import { Kits, NewCollection } from './NewCollection';
import { announce } from '../ui/notice';

/** The address of an empty new item. The server hears of it with the first edit. */
export const newItemUrl = (collection: string) => collectionUrl(collection) + '&new=' + newItemId();

const count = (n: number, one: string, many = one + 's') => `${n.toLocaleString()} ${n === 1 ? one : many}`;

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
      announce(`${copy.name} has the same fields and settings, and no items yet.`);
    } catch (cause) {
      announce(messageOf(cause));
    }
  }
  return (
    <>
      <Menu label={<Icon path={MORE} />} variant="ghost" aria-label={`More for ${collection.name}`}>
        <a href={collectionUrl(collection.id, 'fields')} onClick={follow}>Edit fields</a>
        <a href={collectionUrl(collection.id, 'settings')} onClick={follow}>Settings</a>
        <button type="button" onClick={() => void duplicate()}>Duplicate without items</button>
        <hr />
        <button type="button" disabled={at === 0} onClick={() => void move(-1)}><Icon path={UP} /> Move up</button>
        <button type="button" disabled={at === all.length - 1} onClick={() => void move(1)}><Icon path={DOWN} /> Move down</button>
        <hr />
        <button type="button" class="danger" onClick={() => remove(true)}>Delete</button>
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
      announce(`${name} was deleted.`);
      done();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <Dialog title={`Delete ${name}?`} onDismiss={() => busy || close()}>
      <p>
        {items
          ? `This deletes ${count(items, 'item')} for good${live ? `, and takes ${count(live, 'page')} off the site` : ''}. It cannot be undone.`
          : 'The collection has no items. Its fields and settings are deleted for good.'}
      </p>
      {error && <p class="field-error" role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>Keep it</Button>
        <Button variant="danger" disabled={busy} onClick={() => void remove()}>
          {items ? `Delete ${name} and ${count(items, 'item')}` : `Delete ${name}`}
        </Button>
      </div>
    </Dialog>
  );
}

export function Home({ siteId }: { siteId: string }) {
  const found = useLoaded((signal) => listCollections(siteId, signal), [siteId]);
  const [making, make] = useState<string>();
  const { value: all, error, reload, set } = found;
  const designer = can('manageSchema');
  const writer = can('edit');
  return (
    <section class="collections-home">
      <header class="collection-head">
        <div>
          <h1>Collections</h1>
          <p>Posts, products, people: content that has the same shape and shows up in many places.</p>
        </div>
        {designer && !!all?.length && (
          <Button variant="primary" onClick={() => make('')}>
            <Icon path={PLUS} /> New collection
          </Button>
        )}
      </header>
      {error && <LoadError retry={reload}>Couldn’t load the collections.</LoadError>}
      {!all && !error && <p role="status">Loading collections…</p>}
      {all && !all.length && (designer ? (
        <div class="collections-empty">
          <h2>What do you want to publish?</h2>
          <p>Start with a template and change it later, or design your own fields.</p>
          <Kits choose={make} />
        </div>
      ) : <p>There are no collections yet. An editor or owner can add one.</p>)}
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
                <span>{count(c.items, 'item')}</span>
                <span>{c.live ? `${c.live.toLocaleString()} live` : 'None live'}</span>
                {c.route && <span class="mono">/{c.route}/</span>}
              </span>
              {writer && (
                <Button aria-label={`New ${lower(singular(c))}`} onClick={() => go(newItemUrl(c.id))}>
                  <Icon path={PLUS} /> New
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
    </section>
  );
}
