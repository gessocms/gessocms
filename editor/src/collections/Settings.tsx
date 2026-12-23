import { useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { Button, Input, Select } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useLoaded } from '../ui/loaded';
import { differs, useUnsaved } from '../ui/unsaved';
import { collectionsChanged, createTemplate, listTemplates, patchCollection } from './api';
import { CROSS, Icon, PLUS } from './Icon';
import { lower, plural, type Collection, type FieldType, type Settings, type SortKey } from './model';
import { announce } from './notice';
import { DeleteCollection } from './Home';

const TEXTS: FieldType[] = ['text', 'longtext', 'richtext'];
const UNSORTED: FieldType[] = ['richtext', 'image', 'gallery', 'file', 'multiref', 'repeater', 'json'];
const OWN_SORTS: [string, string][] = [
  ['$published_at', 'First published'], ['$updated_at', 'Last edited'], ['$created_at', 'Created'], ['$title', 'Title'], ['$position', 'By hand'],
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
  const one = lower(draft.singular.trim() || 'item');
  const many = plural({ name: draft.name.trim() || collection.name });
  const readers = (types: FieldType[]) => collection.fields.filter((f) => types.includes(f.type));

  async function save(event: Event) {
    event.preventDefault();
    if (busy) return;
    wait(true);
    errors.clear();
    try {
      const body = {
        name: draft.name.trim(), singular_name: draft.singular.trim(), description: draft.description.trim(),
        route: draft.pages ? draft.route.trim().replace(/^\/+|\/+$/g, '') : null,
        template_page_id: draft.template || null,
        title_field: draft.title || null, settings: draft.settings,
      };
      const result = await withApproval('manageSchema', null, (extra) => patchCollection(collection.id, body, extra));
      if (!result) return;
      done();
      set(draftOf(result.value));
      saved(result.value);
      announce('The settings are saved.');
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
      location.assign('?page=' + encodeURIComponent(page.id));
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
        <h2>Names</h2>
        <div class="stack">
          <div class="pair">
            <label>
              Collection
              <Input required maxLength={64} value={draft.name} disabled={off} onInput={(e) => change({ name: e.currentTarget.value })} {...errors.at('name')} />
              {errors.note('name')}
            </label>
            <label>
              One of them
              <Input maxLength={64} value={draft.singular} disabled={off} placeholder="Post" onInput={(e) => change({ singular: e.currentTarget.value })} {...errors.at('singular_name')} />
              {errors.note('singular_name')}
            </label>
          </div>
          <label>
            What it is for
            <Input maxLength={500} value={draft.description} disabled={off} onInput={(e) => change({ description: e.currentTarget.value })} {...errors.at('description')} />
            {errors.note('description')}
            <small>Readers of the feed see it too.</small>
          </label>
          <label>
            Field that names an item
            <Select value={draft.title} disabled={off} onChange={(e) => change({ title: e.currentTarget.value })} {...errors.at('title_field')}>
              <option value="">None, use the address</option>
              {readers(['text', 'longtext']).map((f) => <option key={f.id} value={f.key}>{f.name}</option>)}
            </Select>
            {errors.note('title_field')}
          </label>
        </div>
      </section>
      <section>
        <h2>Pages</h2>
        <div class="stack">
          <label class="check">
            <input type="checkbox" checked={draft.pages} disabled={off} onChange={(e) => change({ pages: e.currentTarget.checked })} />
            <span>Every {one} has a page of its own<small>Without one, {many} only show up in lists and in other items.</small></span>
          </label>
          {draft.pages && (
            <>
              <label>
                Address
                <span class="address-input"><span aria-hidden="true">/</span>
                  <Input value={draft.route} disabled={off} spellcheck={false} autocapitalize="off" onInput={(e) => change({ route: e.currentTarget.value })} {...errors.at('route', 'route-note')} />
                </span>
                <small id="route-note" class="field-help">
                  {collection.route !== null && draft.route !== collection.route && collection.live
                    ? `${collection.live.toLocaleString()} live ${collection.live === 1 ? 'page moves' : 'pages move'}. The old addresses lead to the new ones.`
                    : `A ${one} is at /${draft.route ? draft.route + '/' : ''}its-name/`}
                </small>
                {errors.note('route')}
              </label>
              <label>
                Design
                <Select value={draft.template} disabled={off || !templates.value} onChange={(e) => change({ template: e.currentTarget.value })} {...errors.at('template')}>
                  <option value="">{templates.value ? 'None yet, so the pages are not made' : 'Loading…'}</option>
                  {templates.value?.map((t) => <option key={t.id} value={t.id}>{t.title}</option>)}
                </Select>
                {errors.note('template')}
              </label>
              {designer && (
                <p class="template-tools">
                  {draft.template && <a class="g-button g-button--secondary" href={'?page=' + encodeURIComponent(draft.template)}>Edit the design</a>}
                  <Button disabled={off || dirty} onClick={() => void design()}><Icon path={PLUS} /> New design from the fields</Button>
                  {dirty && <small class="field-help">Save the settings first.</small>}
                </p>
              )}
            </>
          )}
        </div>
      </section>
      <section>
        <h2>Usual order</h2>
        <p>For lists on pages, feeds and programs that do not ask for another one.</p>
        <Sorts collection={collection} sort={settings.sort ?? []} set={(sort) => setting({ sort })} off={off} />
        {errors.note('settings.sort')}
      </section>
      <section>
        <h2>Search and social</h2>
        <p>What is used when a {one} does not say it itself.</p>
        <div class="stack">
          {picker('Search title', 'title', TEXTS, 'The name of the item')}
          {picker('Search description', 'description', TEXTS, 'Nothing')}
          {picker('Image when shared', 'image', ['image', 'gallery'], 'None')}
        </div>
      </section>
      <section>
        <h2>For readers and programs</h2>
        <div class="stack">
          <label class="check">
            <input type="checkbox" checked={settings.feed} disabled={off} onChange={(e) => setting({ feed: e.currentTarget.checked })} />
            <span>Make a feed (RSS)<small>People and services can subscribe to new {many}.</small></span>
          </label>
          {settings.feed && (
            <label class="check">
              <input type="checkbox" checked={settings.feed_full} disabled={off} onChange={(e) => setting({ feed_full: e.currentTarget.checked })} />
              <span>Put the whole text into the feed<small>Otherwise it holds the description and a link.</small></span>
            </label>
          )}
          <label class="check">
            <input type="checkbox" checked={settings.public_api} disabled={off} onChange={(e) => setting({ public_api: e.currentTarget.checked })} />
            <span>Published {many} can be read with the public API<small>Drafts never can.</small></span>
          </label>
        </div>
      </section>
      {designer && (
        <div class="collection-save">
          {errors.rest()}
          <Button disabled={busy || !dirty} onClick={() => {
            set(first);
            errors.clear();
          }}>Undo changes</Button>
          <Button variant="primary" type="submit" disabled={busy || !dirty}>{busy ? 'Saving…' : 'Save settings'}</Button>
        </div>
      )}
      {designer && (
        <section class="danger-zone">
          <h2>Delete</h2>
          <p>The collection goes with its fields and all items.</p>
          <Button variant="danger" onClick={() => remove(true)}>Delete {collection.name}</Button>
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
    key.endsWith('_at') || type(key) === 'date' || type(key) === 'datetime' ? ['Oldest first', 'Newest first']
      : key === '$position' ? ['First to last', 'Last to first']
      : type(key) === 'number' ? ['Smallest first', 'Largest first'] : ['A to Z', 'Z to A'];
  return (
    <div class="sorts">
      {!sort.length && <p class="muted">Newest first, by the first time they were published.</p>}
      {sort.map(({ field, dir }, i) => {
        const [up, down] = directions(field);
        const change = (next: Partial<SortKey>) => set(sort.map((s, at) => (at === i ? { ...s, ...next } : s)));
        return (
          <div key={i}>
            <Select aria-label={i ? `Then by` : 'Order by'} value={field} disabled={off} onChange={(e) => {
              const next = e.currentTarget.value;
              change({ field: next, dir: next.endsWith('_at') ? 'desc' : 'asc' });
            }}>
              {OWN_SORTS.map(([key, name]) => <option key={key} value={key}>{name}</option>)}
              {fields.map((f) => <option key={f.id} value={f.key}>{f.name}</option>)}
            </Select>
            <Select aria-label="Direction" value={dir} disabled={off} onChange={(e) => change({ dir: e.currentTarget.value as SortKey['dir'] })}>
              <option value="asc">{up}</option>
              <option value="desc">{down}</option>
            </Select>
            <Button variant="ghost" aria-label="Remove this order" disabled={off} onClick={() => set(sort.filter((_, at) => at !== i))}><Icon path={CROSS} /></Button>
          </div>
        );
      })}
      {sort.length < 3 && <Button disabled={off} onClick={() => set([...sort, sort.length ? { field: '$title', dir: 'asc' } : { field: '$published_at', dir: 'desc' }])}>
        <Icon path={PLUS} /> {sort.length ? 'Then by' : 'Choose an order'}
      </Button>}
    </div>
  );
}
