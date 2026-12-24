import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { Button, Dialog } from '../ui/controls';
import { LoadError, useLoaded } from '../ui/loaded';
import { follow, go } from '../ui/route';
import { moved, useSortable } from '../ui/sortable';
import { collectionsChanged, deleteField, getCollection, listRows, orderFields } from './api';
import { FieldForm } from './FieldForm';
import { GRIP, Icon, LEFT, PLUS } from './Icon';
import { collectionUrl, lower, typeOf, TYPES, type Collection, type Field, type FieldType } from './model';
import { announce } from '../ui/notice';
import { CollectionSettings } from './Settings';
import { NO_QUERY } from './table';
import './schema.css';

export function Schema({ siteId, id, show }: { siteId: string; id: string; show: string }) {
  const { value: collection, error, reload, set } = useLoaded((signal) => getCollection(id, signal), [id]);
  useEffect(() => {
    if (collection) document.title = `${collection.name} ${show} · gesso.`;
  }, [collection, show]);
  if (error) return <LoadError retry={reload}>Couldn’t open this collection.</LoadError>;
  if (!collection) return <p role="status">Opening…</p>;
  const changed = (next: Collection) => {
    set(next);
    collectionsChanged();
  };
  return (
    <section class="schema">
      <header class="collection-head">
        <div>
          <a class="item-back" href={collectionUrl(id)} onClick={follow}><Icon path={LEFT} /> {collection.name}</a>
          <h1>{show === 'settings' ? 'Settings' : 'Fields'}</h1>
        </div>
      </header>
      <nav class="view-tabs" aria-label={`Setup of ${collection.name}`}>
        <a href={collectionUrl(id, 'fields')} aria-current={show === 'fields' ? 'page' : undefined} onClick={follow}>Fields</a>
        <a href={collectionUrl(id, 'settings')} aria-current={show === 'settings' ? 'page' : undefined} onClick={follow}>Settings</a>
      </nav>
      {!can('manageSchema') && <p class="item-note">Only editors and owners can change this.</p>}
      {show === 'settings'
        ? <CollectionSettings key={id} collection={collection} saved={changed} deleted={() => go('?tab=Collections')} />
        : <Fields siteId={siteId} collection={collection} set={set} reload={() => {
            reload();
            collectionsChanged();
          }} />}
    </section>
  );
}

/** The kinds of fields to choose from. */
export function TypeList({ choose, not = [] }: { choose: (type: FieldType) => void; not?: FieldType[] }) {
  return (
    <ul class="types">
      {TYPES.filter(({ type }) => !not.includes(type)).map(({ type, name, hint, icon }) => (
        <li key={type}>
          <button type="button" onClick={() => choose(type)}>
            <Icon path={icon} size={20} />
            <strong>{name}</strong>
            <small>{hint}</small>
          </button>
        </li>
      ))}
    </ul>
  );
}

/** What is special about a field, in a few words. */
function facts(field: Field, collection: Collection): string[] {
  const { options } = field;
  return [
    field.key === collection.title_field && 'Names the item',
    field.required && 'Needed to publish',
    options.unique && 'No two the same',
    options.collection && `from ${options.collection}`,
    options.options && (options.options.length === 1 ? 'one choice' : `${options.options.length} choices`),
    options.fields && options.fields.map((f) => f.name).join(', '),
  ].filter((text): text is string => !!text);
}

function Fields({ siteId, collection, set, reload }: {
  siteId: string; collection: Collection; set: (next: Collection) => void; reload: () => void;
}) {
  const designer = can('manageSchema');
  const { fields } = collection;
  const [adding, add] = useState(false);
  const [type, choose] = useState<FieldType>();
  const [editing, edit] = useState<Field>();
  const [removing, remove] = useState<Field>();
  const sending = useRef<Promise<unknown>>(Promise.resolve());
  async function order(from: number, to: number) {
    const next = moved(fields, from, to);
    set({ ...collection, fields: next });
    try {
      // One after the other, so that the last order is the one that stays.
      const ids = next.map((f) => f.id);
      const send = () => withApproval('manageSchema', null, (extra) => orderFields(collection.id, ids, extra));
      const last = sending.current.catch(() => {}).then(send);
      sending.current = last;
      if (await last) collectionsChanged();
      else reload();
    } catch (cause) {
      announce(messageOf(cause));
      reload();
    }
  }
  const { list, handle, row } = useSortable(fields.length, (from, to) => void order(from, to));
  const close = () => {
    add(false);
    choose(undefined);
    edit(undefined);
  };
  return (
    <>
      <p class="schema-intro">
        What every {lower(collection.singular_name || 'item')} is made of. The writing screen shows the fields in this order.
      </p>
      <ol class="field-list" ref={list as never}>
        {fields.map((field, i) => (
          <li key={field.id} class={row(i)}>
            {designer && <button {...handle(i, field.name)}><Icon path={GRIP} /></button>}
            <button type="button" class="field-open" disabled={!designer} onClick={() => edit(field)}>
              <Icon path={typeOf(field.type).icon} size={18} />
              <span>
                <strong>{field.name}</strong>
                <small>{[typeOf(field.type).name, ...facts(field, collection)].join(' · ')}</small>
              </span>
              <code>{field.key}</code>
            </button>
          </li>
        ))}
      </ol>
      {designer && (
        <Button onClick={() => add(true)}><Icon path={PLUS} /> Add a field</Button>
      )}
      {adding && !type && (
        <Dialog title="What kind of field?" class="wide-dialog" onDismiss={close}>
          <TypeList choose={choose} />
        </Dialog>
      )}
      {(type || editing) && (
        <FieldForm
          key={editing?.id ?? type} siteId={siteId} collection={collection} type={type} field={editing}
          back={editing ? undefined : () => choose(undefined)}
          remove={editing ? () => {
            remove(editing);
            edit(undefined);
          } : undefined}
          close={close}
          saved={(name) => {
            close();
            reload();
            announce(editing ? `${name} was saved.` : `${name} was added.`);
          }}
        />
      )}
      {removing && (
        <DeleteField collection={collection} field={removing} close={() => remove(undefined)} done={() => {
          remove(undefined);
          reload();
        }} />
      )}
    </>
  );
}

function DeleteField({ collection, field, close, done }: { collection: Collection; field: Field; close: () => void; done: () => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const { value: used, error: unknown } = useLoaded(
    (signal) => listRows(collection.id, { ...NO_QUERY, filter: [{ field: field.key, op: 'not_empty' }] }, { limit: 1, counts: false, fields: [] }, signal).then((r) => r.total),
    [field.id],
  );
  async function run() {
    wait(true);
    fail('');
    try {
      const change = { siteId: collection.site_id, kind: 'field.delete' as const, targetId: field.id };
      const gone = await withApproval('manageSchema', change, (extra) => deleteField(field.id, extra).then(() => true));
      if (!gone) return close();
      announce(`${field.name} was deleted.`);
      done();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  const items = used === undefined ? '' : `${used.toLocaleString()} ${used === 1 ? 'item' : 'items'}`;
  return (
    <Dialog title={`Delete ${field.name}?`} onDismiss={() => busy || close()}>
      {used === undefined && !unknown ? <p role="status">Checking what it holds…</p>
        : used === 0 ? <p>No item has a value here. Pages that show this field show nothing in its place.</p>
        : <p>{unknown ? 'All its values are' : `What ${items} hold${used === 1 ? 's' : ''} here is`} deleted for good, in drafts and on the site. It cannot be undone.</p>}
      {error && <p class="field-error" role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>Keep it</Button>
        <Button variant="danger" disabled={busy || (used === undefined && !unknown)} onClick={() => void run()}>
          {used ? `Delete it with the values of ${items}` : 'Delete the field'}
        </Button>
      </div>
    </Dialog>
  );
}
