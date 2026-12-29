import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { Button, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useLoaded } from '../ui/loaded';
import { differs, useUnsaved } from '../ui/unsaved';
import { collectionsChanged, createTemplate, listTemplates, patchCollection, type CollectionPatch } from './api';
import { CROSS, Icon, PLUS } from './Icon';
import { designUrl, lower, plural, type Collection, type FieldType, type Settings, type SortKey } from './model';
import { announce } from '../ui/notice';
import { DeleteCollection } from './Home';
import { t } from '../words';

const TEXTS: FieldType[] = ['text', 'longtext', 'richtext'];
const UNSORTED: FieldType[] = ['richtext', 'image', 'gallery', 'file', 'multiref', 'repeater', 'json'];
const OWN_SORTS: [string, string][] = [
  ['$published_at', t('collections.Settings.publication_date')], ['$updated_at', t('collections.Settings.last_edited')], ['$created_at', t('collections.Settings.created')], ['$title', t('collections.Settings.title')], ['$position', t('collections.Settings.by_hand')],
];

interface Draft {
  name: string;
  singular: string;
  description: string;
  pages: boolean;
  route: string;
  template: string;
  title: string;
  settings: Settings;
}
const draftOf = (c: Collection): Draft => ({
  name: c.name, singular: c.singular_name, description: c.description,
  pages: c.route !== null, route: c.route ?? c.slug, template: c.template_page_id ?? '', title: c.title_field ?? '',
  settings: c.settings,
});

const bodyOf = (draft: Draft) => ({
  name: draft.name.trim(), singular_name: draft.singular.trim(), description: draft.description.trim(),
  route: draft.pages ? draft.route.trim().replace(/^\/+|\/+$/g, '') : null,
  template_page_id: draft.template || null,
  title_field: draft.title || null, settings: draft.settings,
});
const changed = <T extends object>(before: T, after: T) =>
  Object.fromEntries(Object.entries(after).filter(([key, value]) => differs(value, before[key as keyof T]))) as Partial<T>;

export function CollectionSettings({ collection, saved, deleted }: { collection: Collection; saved: (next: Collection) => void; deleted: () => void }) {
  const first = draftOf(collection);
  const [draft, set] = useState(first);
  const [busy, wait] = useState(false);
  const [removing, remove] = useState(false);
  const errors = useFieldErrors({ slug: 'route', template_page_id: 'template' });
  const dirty = differs(draft, first);
  const { done } = useUnsaved(dirty);
  const designer = can('manageSchema');
  const off = busy || !designer;
  const templates = useLoaded((signal) => listTemplates(collection.id, signal), [collection.id]);
  const change = (next: Partial<Draft>) => set({ ...draft, ...next });
  const setting = (next: Partial<Settings>) => change({ settings: { ...draft.settings, ...next } });
  const { settings } = draft;
  const one = lower(draft.singular.trim() || t('collections.model.item'));
  const many = plural({ name: draft.name.trim() || collection.name });
  const readers = (types: FieldType[]) => collection.fields.filter((f) => types.includes(f.type));

  async function save(event: Event) {
    event.preventDefault();
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      // Only what was changed here, so that a colleague who saved meanwhile keeps the rest.
      const body: CollectionPatch = changed(bodyOf(first), bodyOf(draft));
      if (!Object.keys(body).length) return set(first);
      if (body.settings) {
        const { seo, ...settings } = changed(first.settings, draft.settings);
        body.settings = { ...settings, ...(seo && { seo: changed(first.settings.seo, seo) }) };
      }
      const result = await withApproval('manageSchema', { siteId: collection.site_id, kind: 'collection.update', targetId: collection.id, change: body, sent: () => set(first) }, (extra) => patchCollection(collection.id, body, extra));
      if (!result) return;
      done();
      set(draftOf(result.value));
      saved(result.value);
      announce(t('collections.Settings.the_settings_are_saved'));
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  async function design() {
    wait(true);
    try {
      const page = await createTemplate(collection.id);
      collectionsChanged();
      location.assign(designUrl(page.id));
    } catch (cause) {
      announce(messageOf(cause));
      wait(false);
    }
  }
  const picker = (label: string, key: keyof Settings['seo'], types: FieldType[], none: string) => (
    <label>
      {label}
      <Select value={settings.seo[key] ?? ''} disabled={off} onChange={(e) => setting({ seo: { ...settings.seo, [key]: e.currentTarget.value || null } })} {...errors.at('settings.seo.' + key)}>
        <option value="">{none}</option>
        {readers(types).map((f) => <option key={f.id} value={f.key}>{f.name}</option>)}
      </Select>
      {errors.note('settings.seo.' + key)}
    </label>
  );
  return (
    <form class="collection-settings" onSubmit={save}>
      <section>
        <h2>{t('collections.Settings.names')}</h2>
        <div class="stack">
          <div class="pair">
            <label>
              {t('collections.Settings.collection')}
              <Input required maxLength={64} value={draft.name} disabled={off} onInput={(e) => change({ name: e.currentTarget.value })} {...errors.at('name')} />
              {errors.note('name')}
            </label>
            <label>
              {t('collections.Settings.one_of_them')}
              <Input maxLength={64} value={draft.singular} disabled={off} placeholder={t('collections.Settings.post')} onInput={(e) => change({ singular: e.currentTarget.value })} {...errors.at('singular_name')} />
              {errors.note('singular_name')}
            </label>
          </div>
          <label>
            {t('collections.Settings.what_it_is_for')}
            <Input maxLength={500} value={draft.description} disabled={off} onInput={(e) => change({ description: e.currentTarget.value })} {...errors.at('description')} />
            {errors.note('description')}
            <small>{t('collections.Settings.readers_of_the_feed_see')}</small>
          </label>
          <label>
            {t('collections.Settings.field_that_names_an_item')}
            <Select value={draft.title} disabled={off} onChange={(e) => change({ title: e.currentTarget.value })} {...errors.at('title_field')}>
              <option value="">{t('collections.Settings.none_use_the_address')}</option>
              {readers(['text', 'longtext']).map((f) => <option key={f.id} value={f.key}>{f.name}</option>)}
            </Select>
            {errors.note('title_field')}
          </label>
        </div>
      </section>
      <section>
        <h2>{t('collections.Settings.pages')}</h2>
        <div class="stack">
          <label class="check">
            <input type="checkbox" checked={draft.pages} disabled={off} onChange={(e) => change({ pages: e.currentTarget.checked })} />
            <span>{t('collections.Settings.every_has_a_page_of', { one })}<small>{t('collections.Settings.without_one_only_show_up', { many })}</small></span>
          </label>
          {draft.pages && (
            <>
              <label>
                {t('collections.Settings.address', { span: <span class="address-input"><span aria-hidden="true">/</span>
                  <Input value={draft.route} disabled={off} spellcheck={false} autocapitalize="off" onInput={(e) => change({ route: e.currentTarget.value })} {...errors.at('route', 'route-note')} />
                </span>, small: <small id="route-note" class="field-help">
                  {collection.route !== null && draft.route !== collection.route && collection.live
                    ? t('collections.Settings.live_the_old_addresses_lead', { live: collection.live.toLocaleString(), value: collection.live === 1 ? t('collections.Settings.page_moves') : t('collections.Settings.pages_move') })
                    : t('collections.Settings.a_is_at_its_name', { one, value: draft.route ? draft.route + '/' : '' })}
                </small>, note: errors.note('route') })}
              </label>
              <label>
                {t('collections.Settings.design')}
                <Select value={draft.template} disabled={off || !templates.value} onChange={(e) => change({ template: e.currentTarget.value })} {...errors.at('template')}>
                  <option value="">{templates.value ? t('collections.Settings.the_built_in_layout') : t('collections.Settings.loading')}</option>
                  {templates.value?.map((t) => <option key={t.id} value={t.id}>{t.title}</option>)}
                </Select>
                {errors.note('template')}
              </label>
              {designer && (
                <p class="template-tools">
                  {draft.template && <a class="g-button g-button--secondary" href={designUrl(draft.template)}>{t('collections.Settings.edit_the_design')}</a>}
                  <Button disabled={off || dirty} onClick={() => void design()}><Icon path={PLUS} /> {t('collections.Settings.new_design_from_the_fields')}</Button>
                  {dirty && <small class="field-help">{t('collections.Settings.save_the_settings_first')}</small>}
                </p>
              )}
            </>
          )}
        </div>
      </section>
      <section>
        <h2>{t('collections.Settings.usual_order')}</h2>
        <p>{t('collections.Settings.for_lists_on_pages_feeds')}</p>
        <Sorts collection={collection} sort={settings.sort ?? []} set={(sort) => setting({ sort })} off={off} />
        {errors.note('settings.sort')}
      </section>
      <section>
        <h2>{t('collections.Settings.search_and_social')}</h2>
        <p>{t('collections.Settings.what_is_used_when_a', { one })}</p>
        <div class="stack">
          {picker(t('collections.Settings.search_title'), 'title', TEXTS, t('collections.Settings.the_name_of_the_item'))}
          {picker(t('collections.Settings.search_description'), 'description', TEXTS, t('collections.Settings.nothing'))}
          {picker(t('collections.Settings.image_when_shared'), 'image', ['image', 'gallery'], t('collections.Settings.none'))}
        </div>
      </section>
      <section>
        <h2>{t('collections.Settings.for_readers_and_programs')}</h2>
        <div class="stack">
          <label class="check">
            <input type="checkbox" checked={settings.feed} disabled={off} onChange={(e) => setting({ feed: e.currentTarget.checked })} />
            <span>{t('collections.Settings.make_a_feed_rss')}<small>{t('collections.Settings.people_and_services_can_subscribe', { many })}</small></span>
          </label>
          {settings.feed && (
            <label class="check">
              <input type="checkbox" checked={settings.feed_full} disabled={off} onChange={(e) => setting({ feed_full: e.currentTarget.checked })} />
              <span>{t('collections.Settings.put_the_whole_text_into')}<small>{t('collections.Settings.otherwise_it_holds_the_description')}</small></span>
            </label>
          )}
          <label class="check">
            <input type="checkbox" checked={settings.public_api} disabled={off} onChange={(e) => setting({ public_api: e.currentTarget.checked })} />
            <span>{t('collections.Settings.published_can_be_read_with', { many })}<small>{t('collections.Settings.drafts_never_can')}</small></span>
          </label>
        </div>
      </section>
      {designer && (
        <div class="collection-save">
          {errors.rest()}
          <Button disabled={busy || !dirty} onClick={() => {
            set(first);
            errors.clear();
          }}>{t('collections.Settings.undo_changes')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !dirty}>{busy ? t('collections.Settings.saving') : t('collections.Settings.save_settings')}</Button>
        </div>
      )}
      {designer && (
        <section class="danger-zone">
          <h2>{t('collections.Settings.delete')}</h2>
          <p>{t('collections.Settings.the_collection_goes_with_its')}</p>
          <Button variant="danger" onClick={() => remove(true)}>{t('collections.Settings.delete_2', { name: collection.name })}</Button>
        </section>
      )}
      {removing && <DeleteCollection collection={collection} close={() => remove(false)} done={() => {
        done();
        deleted();
      }} />}
    </form>
  );
}

function Sorts({ collection, sort, set, off }: { collection: Collection; sort: SortKey[]; set: (next: SortKey[]) => void; off: boolean }) {
  const fields = collection.fields.filter((f) => !UNSORTED.includes(f.type));
  const type = (key: string) => collection.fields.find((f) => f.key === key)?.type;
  const directions = (key: string): [string, string] =>
    key.endsWith('_at') || type(key) === 'date' || type(key) === 'datetime' ? [t('collections.Settings.oldest_first'), t('collections.Settings.newest_first')]
      : key === '$position' ? [t('collections.Settings.first_to_last'), t('collections.Settings.last_to_first')]
      : type(key) === 'number' ? [t('collections.Settings.smallest_first'), t('collections.Settings.largest_first')] : [t('collections.Settings.a_to_z'), t('collections.Settings.z_to_a')];
  return (
    <div class="sorts">
      {!sort.length && <p class="muted">{t('collections.Settings.newest_first_by_the_first')}</p>}
      {sort.map(({ field, dir }, i) => {
        const [up, down] = directions(field);
        const change = (next: Partial<SortKey>) => set(sort.map((s, at) => (at === i ? { ...s, ...next } : s)));
        return (
          <div key={i}>
            <Select aria-label={i ? t('collections.Settings.then_by') : t('collections.Settings.order_by')} value={field} disabled={off} onChange={(e) => {
              const next = e.currentTarget.value;
              change({ field: next, dir: next.endsWith('_at') ? 'desc' : 'asc' });
            }}>
              {OWN_SORTS.map(([key, name]) => <option key={key} value={key}>{name}</option>)}
              {fields.map((f) => <option key={f.id} value={f.key}>{f.name}</option>)}
            </Select>
            <Select aria-label={t('collections.Settings.direction')} value={dir} disabled={off} onChange={(e) => change({ dir: e.currentTarget.value as SortKey['dir'] })}>
              <option value="asc">{up}</option>
              <option value="desc">{down}</option>
            </Select>
            <Button variant="ghost" aria-label={t('collections.Settings.remove_this_order')} disabled={off} onClick={() => set(sort.filter((_, at) => at !== i))}><Icon path={CROSS} /></Button>
          </div>
        );
      })}
      {sort.length < 3 && <Button disabled={off} onClick={() => set([...sort, sort.length ? { field: '$title', dir: 'asc' } : { field: '$published_at', dir: 'desc' }])}>
        <Icon path={PLUS} /> {sort.length ? t('collections.Settings.then_by') : t('collections.Settings.choose_an_order')}
      </Button>}
    </div>
  );
}
