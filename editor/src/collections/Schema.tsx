import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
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
import { t } from '../words';

export function Schema({ siteId, id, show }: { siteId: string; id: string; show: string }) {
  const { value: collection, error, reload, set } = useLoaded((signal) => getCollection(id, signal), [id]);
  useEffect(() => {
    if (collection) document.title = `${collection.name} ${show} · gesso.`;
  }, [collection, show]);
  if (error) return <LoadError retry={reload}>{t('collections.Schema.couldnt_open_this_collection')}</LoadError>;
  if (!collection) return <p role="status">{t('collections.Schema.opening')}</p>;
  const changed = (next: Collection) => {
    set(next);
    collectionsChanged();
  };
  return (
    <section class="schema">
      <header class="collection-head">
        <div>
          <a class="item-back" href={collectionUrl(id)} onClick={follow}><Icon path={LEFT} /> {collection.name}</a>
          <h1>{show === 'settings' ? t('collections.Schema.settings') : t('collections.Schema.fields')}</h1>
        </div>
      </header>
      <nav class="view-tabs" aria-label={t('collections.Schema.setup_of', { name: collection.name })}>
        <a href={collectionUrl(id, 'fields')} aria-current={show === 'fields' ? 'page' : undefined} onClick={follow}>{t('collections.Schema.fields')}</a>
        <a href={collectionUrl(id, 'settings')} aria-current={show === 'settings' ? 'page' : undefined} onClick={follow}>{t('collections.Schema.settings')}</a>
      </nav>
      {!can('manageSchema') && <p class="item-note">{t('collections.Schema.only_editors_and_owners_can')}</p>}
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
    field.key === collection.title_field && t('collections.Schema.names_the_item'),
    field.required && t('collections.Schema.needed_to_publish'),
    options.unique && t('collections.Schema.no_two_the_same'),
    options.collection && t('collections.Schema.from', { collection: options.collection }),
    options.options && (options.options.length === 1 ? t('collections.Schema.one_choice') : t('collections.Schema.choices', { count: options.options.length })),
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
        {t('collections.Schema.what_every_is_made_of', { singular_name: lower(collection.singular_name || 'item') })}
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
        <Button onClick={() => add(true)}><Icon path={PLUS} /> {t('collections.Schema.add_a_field')}</Button>
      )}
      {adding && !type && (
        <Dialog title={t('collections.Schema.what_kind_of_field')} class="wide-dialog" onDismiss={close}>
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
            announce(editing ? t('collections.Schema.was_saved', { name }) : t('collections.Schema.was_added', { name }));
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
      announce(t('collections.Schema.was_deleted', { name: field.name }));
      done();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  const items = used === undefined ? '' : `${used.toLocaleString()} ${used === 1 ? t('collections.Schema.item') : t('collections.Schema.items')}`;
  return (
    <Dialog title={t('collections.Schema.delete', { name: field.name })} onDismiss={() => busy || close()}>
      {used === undefined && !unknown ? <p role="status">{t('collections.Schema.checking_what_it_holds')}</p>
        : used === 0 ? <p>{t('collections.Schema.no_item_has_a_value')}</p>
        : <p>{unknown ? t('collections.Schema.all_its_values_are') : t('collections.Schema.what_hold_here_is', { items, value: used === 1 ? 's' : '' })} {t('collections.Schema.deleted_for_good_in_drafts')}</p>}
      {error && <p class="field-error" role="alert">{error}</p>}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={close}>{t('collections.Schema.keep_it')}</Button>
        <Button variant="danger" disabled={busy || (used === undefined && !unknown)} onClick={() => void run()}>
          {used ? t('collections.Schema.delete_it_with_the_values', { items }) : t('collections.Schema.delete_the_field')}
        </Button>
      </div>
    </Dialog>
  );
}
