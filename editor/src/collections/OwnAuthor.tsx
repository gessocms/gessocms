import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { can, everywhere } from '../state/role';
import { Button } from '../ui/controls';
import { announce } from '../ui/notice';
import { t } from '../words';
import { createItem } from './api';
import { titleField, type Choice, type Field, type Value } from './model';
import { chooseOwn, readOwn, type Own } from './own';
import { allCollections } from './collectionList';

/**
 * Below a field that names who wrote something: add yourself when nobody there has your name,
 * or keep whom you have just chosen for your next items.
 */
export function OwnAuthor({ siteId, collection, field, value, refs, pick }: {
  siteId: string;
  collection: string;
  field: Field;
  value: Value | undefined;
  refs: ReadonlyMap<string, Choice>;
  /** Take this entry into the field. */
  pick: (choice: Choice) => void;
}) {
  const chosen = (Array.isArray(value) ? value : [value]).filter((id): id is string => typeof id === 'string');
  const only = chosen.length === 1 ? refs.get(chosen[0]!) : undefined;
  const [before] = useState(only?.id);
  const [own, set] = useState<Own>();
  const [busy, wait] = useState(false);
  // Nothing to ask while the field says what it said when it was opened.
  const asks = !chosen.length || (!!only && only.id !== before);
  useEffect(() => {
    if (!asks || own) return;
    let live = true;
    readOwn(collection).then((found) => live && set(found), () => {});
    return () => void (live = false);
  }, [asks, collection]);
  const at = own?.fields[field.key];
  if (!asks || !own || !at) return null;

  const run = (work: () => Promise<string>) => async () => {
    if (busy) return;
    wait(true);
    try {
      announce(await work());
    } catch (cause) {
      announce(messageOf(cause));
    } finally {
      wait(false);
    }
  };
  const keep = (item: Choice) => set({ ...own, fields: { ...own.fields, [field.key]: { ...at, item } } });
  const mine = run(async () => {
    await chooseOwn(at.collection, only!.id);
    keep(only!);
    return t('collections.OwnAuthor.kept', { name: only!.title });
  });
  const add = run(async () => {
    const people = (await allCollections(siteId)).find(({ id }) => id === at.collection);
    const named = people && titleField(people);
    if (!named) throw new Error(t('collections.OwnAuthor.no_name'));
    const { id, collection_id, title, slug, state } = await createItem(at.collection, { [named.key]: own.name });
    const item = { id, collection_id, title, slug, state } as Choice;
    await chooseOwn(at.collection, id);
    keep(item);
    pick(item);
    return t('collections.OwnAuthor.added', { name: title });
  });
  if (!chosen.length && at.item) {
    return <Button variant="ghost" class="address-follow" onClick={() => pick(at.item!)}>{t('collections.OwnAuthor.me', { name: at.item.title })}</Button>;
  }
  if (!chosen.length) {
    return own.name && can('edit') && everywhere() ? <Button variant="ghost" class="address-follow" disabled={busy} onClick={() => void add()}>{t('collections.OwnAuthor.add', { name: own.name })}</Button> : null;
  }
  return only && only.id !== at.item?.id ? <Button variant="ghost" class="address-follow" disabled={busy} onClick={() => void mine()}>{t('collections.OwnAuthor.keep', { name: only.title })}</Button> : null;
}
