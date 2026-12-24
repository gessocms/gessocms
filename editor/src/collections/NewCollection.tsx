import { useEffect, useState } from 'preact/hooks';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { LoadError, useLoaded } from '../ui/loaded';
import { go } from '../ui/route';
import { useUnsaved } from '../ui/unsaved';
import { collectionsChanged, createCollection, listKits } from './api';
import { collectionUrl, lower, typeOf, type Collection, type Kit } from './model';
import { announce } from '../ui/notice';
import { Icon } from './Icon';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

/** Templates to start a collection from. */
export function Kits({ choose, chosen }: { choose: (id: string) => void; chosen?: string }) {
  const { value: kits, error, reload } = useLoaded(listKits, []);
  if (error) return <LoadError retry={reload}>{t('collections.NewCollection.couldnt_load_the_templates')}</LoadError>;
  if (!kits) return <Skeleton label={t('collections.NewCollection.loading_templates')} />;
  const all: Pick<Kit, 'id' | 'name' | 'description' | 'fields'>[] = [
    ...kits,
    { id: 'blank', name: t('collections.NewCollection.your_own'), description: t('collections.NewCollection.start_with_a_title_and'), fields: [] },
  ];
  return (
    <ul class="kits">
      {all.map((kit) => (
        <li key={kit.id}>
          <button type="button" aria-pressed={chosen === undefined ? undefined : chosen === kit.id} onClick={() => choose(kit.id)}>
            <span class="kit-fields" aria-hidden="true">
              {kit.fields.slice(0, 5).map((f) => <Icon key={f.key} path={typeOf(f.type).icon} size={15} />)}
              {!kit.fields.length && <Icon path="M12 5v14 M5 12h14" size={15} />}
            </span>
            <strong>{kit.name}</strong>
            <span>{kit.description}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

const names = (list: string[]) => (list.length > 1 ? t('collections.NewCollection.and', { list: list.slice(0, -1).join(', '), at: list.at(-1) }) : list[0]);

export function NewCollection({ siteId, kit: first, known, close }: {
  siteId: string;
  /** The template that was chosen already, if any. */
  kit: string;
  known: Collection[];
  close: () => void;
}) {
  const { value: kits } = useLoaded(listKits, []);
  const [id, choose] = useState(first);
  const kit = kits?.find((k) => k.id === id);
  const [name, setName] = useState('');
  const [one, setOne] = useState('');
  const [related, setRelated] = useState(true);
  const [pages, setPages] = useState(true);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors({ slug: 'name' });
  const { mayClose, done } = useUnsaved(name.trim() !== (kit?.name ?? '') || one.trim() !== (kit?.singular_name ?? ''));
  useEffect(() => {
    if (!kit) return;
    setName(kit.name);
    setOne(kit.singular_name);
  }, [kit]);
  // Collections that fields of the template point into, and that are not there yet.
  const missing = (kit?.fields ?? [])
    .map((f) => f.options?.collection)
    .filter((slug, i, all): slug is string => !!slug && all.indexOf(slug) === i && !known.some((c) => c.slug === slug))
    .map((slug) => kits?.find((k) => k.id === slug)?.name ?? slug);

  async function create(event: Event) {
    event.preventDefault();
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      const made = await createCollection(siteId, {
        name: name.trim(),
        singular_name: one.trim() || undefined,
        ...(kit && { kit: kit.id, related: missing.length > 0 && related, pages: !!kit.route && pages }),
      });
      collectionsChanged();
      done();
      announce(kit ? t('collections.NewCollection.is_ready_write_the_first', { name: made.name }) : t('collections.NewCollection.is_ready_add_the_fields', { name: made.name }));
      go(collectionUrl(made.id, kit ? undefined : 'fields'));
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }

  return (
    <Dialog title={id ? t('collections.NewCollection.name_the_collection') : t('collections.NewCollection.new_collection')} class={id ? '' : 'wide-dialog'} onDismiss={() => !busy && mayClose() && close()}>
      {!id ? (
        <Kits choose={choose} />
      ) : (
        <form class="stack" onSubmit={create}>
          {kit && <p class="muted">{t('collections.NewCollection.with_you_can_change_all', { fields: names(kit.fields.map((f) => f.name)) })}</p>}
          <label>
            {t('collections.NewCollection.name')}
            <Input required autofocus maxLength={64} value={name} placeholder={t('collections.NewCollection.recipes')} disabled={busy}
              onInput={(e) => setName(e.currentTarget.value)} {...errors.at('name')} />
            {errors.note('name')}
          </label>
          <label>
            {t('collections.NewCollection.what_one_of_them_is')}
            <Input maxLength={64} value={one} placeholder={t('collections.NewCollection.recipe')} disabled={busy}
              onInput={(e) => setOne(e.currentTarget.value)} {...errors.at('singular_name')} />
            {errors.note('singular_name')}
          </label>
          {missing.length > 0 && (
            <label class="check">
              <input type="checkbox" checked={related} disabled={busy} onChange={(e) => setRelated(e.currentTarget.checked)} />
              <span>
                {t('collections.NewCollection.also_add', { missing: names(missing) })}
                <small>{t('collections.NewCollection.point_to_them_without_them', { name: kit!.name })}</small>
              </span>
            </label>
          )}
          {kit?.route && (
            <label class="check">
              <input type="checkbox" checked={pages} disabled={busy} onChange={(e) => setPages(e.currentTarget.checked)} />
              <span>
                {t('collections.NewCollection.also_make_the_pages_visitors')}
                <small>{t('collections.NewCollection.a_design_for_every_and', { one: lower(one.trim() || kit.singular_name), route: kit.route })}</small>
              </span>
            </label>
          )}
          {errors.rest()}
          <div class="confirm-actions">
            {!first && <Button disabled={busy} onClick={() => mayClose() && choose('')}>{t('collections.NewCollection.back')}</Button>}
            <Button variant="primary" type="submit" disabled={busy || !name.trim()}>
              {busy ? t('collections.NewCollection.creating') : t('collections.NewCollection.create_collection')}
            </Button>
          </div>
        </form>
      )}
    </Dialog>
  );
}
