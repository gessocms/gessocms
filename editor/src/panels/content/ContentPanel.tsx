import { Table } from '../../ui/controls';
import { Component } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import '../../nav';
import { withApproval, type ChangeKind } from '../../pages/approvals';
import { RichTextField } from '../../richtext/Lazy';
import { slugify } from '../../slug';
import type { GessoHost } from '../../state';
import { can, type Permission } from '../../state/role';
import { differs, useUnsaved } from '../../ui/unsaved';
import {
  appendById,
  createHttpContent,
  dataValue,
  FIELD_TYPES,
  fieldKey,
  isFieldType,
  isSimpleField,
  itemTitle,
  titleKey,
  type Collection,
  type ContentApi,
  type DataValue,
  type Field,
  type FieldError,
  type FieldType,
  type Item,
  type ItemData,
  type PageRow,
} from './api';
import { isAhead, saveItem, type Draft, type Saving } from './save';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}

type FieldForm = { mode: 'create' } | { mode: 'edit'; field: Field };
type FieldDraft = { name: string; key: string; type: FieldType; required: boolean; autoKey: boolean };

/** The form. `item` is what it started from; without it the form makes a new one. */
type Sheet = Draft & { collection: Collection; item?: Item };

const sheetOf = (collection: Collection, item: Item): Sheet => ({
  collection,
  item,
  slug: item.slug,
  data: item.data,
  status: item.status,
});

const itemId = (sheet: Sheet) => sheet.item?.id ?? '';

function emptyData(fields: Field[]): ItemData {
  const data: ItemData = {};
  for (const f of fields) {
    if (f.required && f.type === 'text') data[f.key] = '';
  }
  return data;
}

function errField(e: unknown): FieldError | null {
  if (e && typeof e === 'object' && 'message' in e && 'status' in e && 'field' in e) {
    const o = e;
    if (typeof o.message === 'string' && typeof o.status === 'number') {
      return { ...o, status: o.status, message: o.message, field: typeof o.field === 'string' ? o.field : null };
    }
  }
  return null;
}

function formatUpdated(ms: number): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return '';
  return d.toISOString().slice(0, 10);
}

function FieldInput({
  field,
  value,
  disabled,
  error,
  onChange,
  onUploading,
}: {
  field: Field;
  value: DataValue | undefined;
  disabled: boolean;
  error: string | null;
  onChange: (v: DataValue) => void;
  onUploading: (count: number) => void;
}) {
  const name = field.name;
  const invalid = error ? true : undefined;
  if (field.type === 'bool') {
    return (
      <label class="field">
        <span>
          <input
            type="checkbox"
            checked={value === true}
            disabled={disabled}
            aria-invalid={invalid}
            onInput={(e) => onChange(e.currentTarget.checked)}
          />{' '}
          {name}
        </span>
        {error && <span role="alert">{error}</span>}
      </label>
    );
  }
  if (field.type === 'number') {
    return (
      <label class="field">
        {name}
        <input
          type="number"
          value={typeof value === 'number' ? String(value) : ''}
          disabled={disabled}
          required={field.required}
          aria-invalid={invalid}
          onInput={(e) => {
            const n = e.currentTarget.valueAsNumber;
            onChange(Number.isFinite(n) ? n : null);
          }}
        />
        {error && <span role="alert">{error}</span>}
      </label>
    );
  }
  if (field.type === 'date') {
    return (
      <label class="field">
        {name}
        <input
          type="date"
          value={typeof value === 'string' ? value : ''}
          disabled={disabled}
          required={field.required}
          aria-invalid={invalid}
          onInput={(e) => onChange(e.currentTarget.value || null)}
        />
        {error && <span role="alert">{error}</span>}
      </label>
    );
  }
  const text = typeof value === 'string' ? value : '';
  if ((value && typeof value === 'object') || ['gallery', 'multiref', 'repeater', 'json'].includes(field.type)) {
    const count = Array.isArray(value) ? value.length : value ? 1 : 0;
    return (
      <div class="field">
        {name}
        <span class="content-muted">{count ? `${count} ${count === 1 ? 'entry' : 'entries'}, kept as they are` : 'Empty'}</span>
        {error && <span role="alert">{error}</span>}
      </div>
    );
  }
  if (field.type === 'longtext') {
    return (
      <label class="field">
        {name}
        <textarea
          rows={4}
          value={text}
          disabled={disabled}
          required={field.required}
          aria-invalid={invalid}
          onInput={(e) => onChange(e.currentTarget.value)}
        />
        {error && <span role="alert">{error}</span>}
      </label>
    );
  }
  if (field.type === 'richtext') {
    return (
      <RichTextField label={name} value={text} disabled={disabled} required={field.required} error={error} onChange={onChange} onUploading={onUploading} />
    );
  }
  return (
    <label class="field">
      {name}
      <input
        value={text}
        disabled={disabled}
        required={field.required}
        aria-invalid={invalid}
        onInput={(e) => onChange(e.currentTarget.value)}
      />
      {error && <span role="alert">{error}</span>}
    </label>
  );
}

type ItemRowProps = {
  api: ContentApi;
  siteId: string | null;
  item: Item;
  collection: Collection;
  canEdit: boolean;
  error: string | null;
  onSaved: (item: Item) => void;
  onOpen: () => void;
  onError: (message: string) => void;
};

/** Run a change that may need somebody's approval. Undefined: it was not made. */
function change<T>(
  api: ContentApi,
  siteId: string | null,
  permission: Permission,
  kind: ChangeKind,
  targetId: string,
  body: unknown,
  run: (api: ContentApi) => Promise<T>,
): Promise<{ value: T } | undefined> {
  return withApproval(permission, siteId ? { siteId, kind, targetId, change: body } : null, (headers) =>
    run(headers ? createHttpContent(headers) : api),
  );
}

/** How the live site is changed for one item. */
function live(api: ContentApi, siteId: string | null, item: Item): Saving['live'] {
  return (kind, body, run) => change(api, siteId, 'publish', kind, item.id, body, run);
}

const TAKEN_OFFLINE = 'Somebody took this item off the site in the meantime. Your changes are saved as a draft.';

function ItemRowView({
  api,
  siteId,
  item,
  collection,
  canEdit,
  error,
  onSaved,
  onOpen,
  onError,
}: ItemRowProps) {
  const key = titleKey(collection);
  const titleValue = dataValue(item.data, key);
  const savedTitle = typeof titleValue === 'string' ? titleValue : '';
  const [title, setTitle] = useState(savedTitle);
  const [slug, setSlug] = useState(item.slug);
  // A list that loads again leaves what somebody is typing alone.
  useEffect(() => setTitle(savedTitle), [savedTitle]);
  useEffect(() => setSlug(item.slug), [item.slug]);

  const save = (edit: Partial<Draft>, revert: () => void) => {
    const next = { slug: item.slug, data: item.data, status: item.status, ...edit };
    // Edits that wait for somebody to publish them do not go out with this one.
    saveItem(api, item, next, { live: live(api, siteId, item), saved: onSaved }, { draftOnly: !edit.status && isAhead(item) }).then(
      (result) => {
        onSaved(result.item);
        if (result.offline) onError(TAKEN_OFFLINE);
      },
      (e: unknown) => {
        const failure = errField(e);
        if (failure?.theirs) onSaved(failure.theirs);
        revert();
        onError(e instanceof Error ? e.message : (failure?.message ?? "Couldn't save."));
      },
    );
  };

  const titleField = collection.fields.find((f) => f.key === key && isSimpleField(f.type));
  return (
    <tr aria-label={itemTitle(item, key)}>
      <td>
        {canEdit && titleField ? (
          <input
            aria-label={`title, ${item.slug}`}
            value={title}
            aria-invalid={error ? true : undefined}
            onInput={(e) => setTitle(e.currentTarget.value)}
            onBlur={(e) => {
              const value = e.currentTarget.value;
              if (value === savedTitle) return;
              save({ data: { ...item.data, [key]: value } }, () => setTitle(savedTitle));
            }}
          />
        ) : (
          itemTitle(item, key)
        )}
      </td>
      <td>
        {canEdit ? (
          <input
            aria-label={`slug, ${item.slug}`}
            value={slug}
            aria-invalid={error ? true : undefined}
            onInput={(e) => setSlug(e.currentTarget.value)}
            onBlur={(e) => {
              const value = e.currentTarget.value;
              if (value === item.slug) return;
              save({ slug: value }, () => setSlug(item.slug));
            }}
          />
        ) : (
          item.slug
        )}
      </td>
      <td>
        {canEdit ? (
          <select
            aria-label={`status, ${item.slug}`}
            value={item.status}
            onChange={(e) => {
              const v = e.currentTarget.value;
              // The saved status stays until the change is made.
              e.currentTarget.value = item.status;
              if ((v === 'draft' || v === 'published') && v !== item.status) save({ status: v }, () => undefined);
            }}
          >
            <option value="draft">draft</option>
            <option value="published">published</option>
          </select>
        ) : (
          item.status
        )}
        {isAhead(item) && <span class="content-muted"> Unpublished changes</span>}
      </td>
      <td class="content-muted">
        <button type="button" class="content-link" aria-label={`Open ${itemTitle(item, key)}`} onClick={onOpen}>
          Open
        </button>
        <span> {formatUpdated(item.updated_at)}</span>
        {error && <span role="alert"> {error}</span>}
      </td>
    </tr>
  );
}

export class ItemRow extends Component<ItemRowProps> {
  shouldComponentUpdate(next: ItemRowProps) {
    const p = this.props;
    return (
      next.item !== p.item ||
      next.error !== p.error ||
      next.canEdit !== p.canEdit ||
      next.collection !== p.collection ||
      next.api !== p.api ||
      next.siteId !== p.siteId
    );
  }
  render() {
    return <ItemRowView {...this.props} />;
  }
}

/** The page that every item of a collection is shown with. */
function PageDesign({ collection }: { collection: Collection }) {
  const [Design, setDesign] = useState<typeof import('../../pages/Templates').DesignButton | null>(null);
  useEffect(() => {
    const url = './templates.js';
    void (import.meta.env.DEV ? import('../../pages/Templates') : import(/* @vite-ignore */ url)).then((m) => setDesign(() => m.DesignButton), () => {});
  }, []);
  const { id, name, slug, singular_name = '', route = null, template_page_id = null } = collection;
  return Design && <p><Design class="content-link" collection={{ id, name, slug, singular_name, route, template_page_id }} /></p>;
}

export function ContentPanel({ collectionsOnly = false } = {}) {
  const currentPageId = host().useDoc((s) => s.page?.id ?? null);
  const [api, setApi] = useState<ContentApi | null>(() => (import.meta.env.DEV ? null : createHttpContent()));
  const canEdit = can('edit');
  const schema = can('manageSchema');
  const [pages, setPages] = useState<PageRow[]>([]);
  const [pagesAfter, setPagesAfter] = useState<string | null>(null);
  const [collections, setCollections] = useState<Collection[]>([]);
  const [collectionId, setCollectionId] = useState<string | null>(null);
  const [items, setItems] = useState<Item[]>([]);
  const [itemsAfter, setItemsAfter] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [sheet, setSheet] = useState<Sheet | null>(null);
  // The item as its form was opened. Another item in the same form starts again.
  const opened = useRef<Sheet | null>(null);
  if (!sheet || !opened.current || itemId(sheet) !== itemId(opened.current)) opened.current = sheet;
  const unsaved = useUnsaved(differs(sheet, opened.current));
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [rowErrors, setRowErrors] = useState<Record<string, string>>({});
  /** What somebody else made of the open item, while it conflicts with the form. */
  const [theirs, setTheirs] = useState<{ item: Item; both: string[] } | null>(null);
  const [notice, setNotice] = useState('');
  const [busy, setBusy] = useState(false);
  const [uploading, setUploading] = useState<Record<string, number>>({});
  const [newName, setNewName] = useState('');
  const [addingCollection, setAddingCollection] = useState(false);
  const [fieldForm, setFieldForm] = useState<FieldForm | null>(null);
  const [fieldDraft, setFieldDraft] = useState<FieldDraft>({
    name: '',
    key: '',
    type: 'text',
    required: false,
    autoKey: true,
  });
  const [removing, setRemoving] = useState<string | null>(null);
  const [siteId, setSiteId] = useState<string | null>(null);
  const [pageEdit, setPageEdit] = useState<{ id: string; title: string; slug: string } | null>(null);
  const [trashed, setTrashed] = useState<PageRow[]>([]);
  const [restored, setRestored] = useState('');
  const [collectionEdit, setCollectionEdit] = useState<string>('');
  const [confirmCollection, setConfirmCollection] = useState(false);

  const collection = collections.find((c) => c.id === collectionId) ?? null;
  const nameKey = collection ? titleKey(collection) : 'title';

  useEffect(() => {
    if (!import.meta.env.DEV) return;
    let live = true;
    Promise.all([import('./mock'), import('./fixtures')]).then(
      ([mock, fixtures]) => {
        if (!live) return;
        setApi(
          mock.createMockContent({
            collections: fixtures.fixtureCollections,
            items: fixtures.fixtureItems,
            pages: fixtures.fixturePages,
            sites: fixtures.fixtureSites,
          }),
        );
      },
      () => {
        if (live) setLoadError("Couldn't load content.");
      },
    );
    return () => {
      live = false;
    };
  }, []);

  /** Inbox, calendar and mail link to an item as `?item=`. */
  async function openLinked(from: ContentApi, known: Collection[]) {
    const url = new URL(location.href);
    const id = collectionsOnly && url.searchParams.get('item');
    if (!id) return;
    for (const key of ['item', 'comment', 'review']) url.searchParams.delete(key);
    history.replaceState(history.state, '', url);
    const item = await from.getItem(id).catch(() => null);
    const into = known.find((c) => c.id === item?.collection_id);
    if (!item || !into) {
      setErrors({ _: 'This item is gone.' });
      return;
    }
    setCollectionId(into.id);
    openSheet(sheetOf(into, item));
  }

  useEffect(() => {
    if (!api) return;
    let cancelled = false;
    setLoadError(null);
    api
      .listSites()
      .then((sites) => {
        if (cancelled) return;
        const site = sites[0];
        if (!site) {
          setSiteId(null);
          setPages([]);
          setCollections([]);
          return;
        }
        setSiteId(site.id);
        return Promise.all([
          collectionsOnly ? null : api.listPages(site.id),
          api.listCollections(site.id),
          collectionsOnly ? null : api.listTrashed(site.id),
        ]).then(([p, c, t]) => {
          if (cancelled) return;
          if (p) {
            setPages(p.pages);
            setPagesAfter(p.next_after);
          }
          if (t) setTrashed(t.pages);
          setCollections(c);
          setCollectionId((id) => (id && c.some((x) => x.id === id) ? id : (c[0]?.id ?? null)));
          return openLinked(api, c);
        });
      })
      .catch(() => {
        if (!cancelled) setLoadError("Couldn't load content.");
      });
    return () => {
      cancelled = true;
    };
  }, [api, collectionsOnly]);

  useEffect(() => {
    if (!api || !collectionId) {
      setItems([]);
      setItemsAfter(null);
      return;
    }
    let cancelled = false;
    api.listItems(collectionId).then(
      (page) => {
        if (!cancelled) {
          setItems(page.items);
          setItemsAfter(page.next_after);
        }
      },
      () => {
        if (!cancelled) setLoadError("Couldn't load items.");
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, collectionId]);

  useEffect(() => {
    setCollectionEdit(collection?.name ?? '');
    setConfirmCollection(false);
  }, [collectionId, collection?.name]);

  const showErr = (e: unknown) => {
    const fe = errField(e);
    if (!fe) {
      setErrors({ _: e instanceof Error && e.message ? e.message : "Couldn't save." });
      return;
    }
    if (fe.status === 403) setErrors({ _: "You can't edit this." });
    else if (fe.problems) setErrors(Object.fromEntries(fe.problems.map((p) => [p.field, p.message]).reverse()));
    else if (fe.field) setErrors({ [fe.field]: fe.message });
    else setErrors({ _: fe.message });
  };

  const openSheet = (next: Sheet | null) => {
    setErrors({});
    setTheirs(null);
    setNotice('');
    setSheet(next);
  };

  const openCreate = () => {
    if (!collection) return;
    openSheet({ collection, slug: '', data: emptyData(collection.fields), status: 'draft' });
  };

  const keepItem = (item: Item) =>
    setItems((rows) => [...rows.filter((r) => r.id !== item.id), item].sort((a, b) => (a.slug < b.slug ? -1 : 1)));

  const submitSheet = (accept?: number) => {
    if (!sheet || busy || !api) return;
    setBusy(true);
    setErrors({});
    setTheirs(null);
    const fail = (e: unknown) => {
      showErr(e);
      const failure = errField(e);
      setTheirs(failure?.theirs ? { item: failure.theirs, both: failure.both ?? [] } : null);
    };
    const { collection: into, item, slug, data, status } = sheet;
    if (item) {
      const saved = (now: Item) => {
        keepItem(now);
        setSheet((open) => open && { ...open, item: now });
      };
      saveItem(api, item, { slug, data, status }, { live: live(api, siteId, item), saved }, { accept })
        .then((result) => {
          keepItem(result.item);
          openSheet(result.offline ? sheetOf(into, result.item) : null);
          if (result.offline) setNotice(TAKEN_OFFLINE);
        }, fail)
        .finally(() => setBusy(false));
      return;
    }
    // Without a slug the server makes one from the title.
    const body = { ...(slug && { slug }), data, status };
    change(api, siteId, status === 'published' ? 'publish' : 'edit', 'item.create', into.id, body, (via) =>
      via.createItem(into.id, slug, data, status),
    )
      .then((result) => {
        if (result) keepItem(result.value);
        openSheet(null);
      }, fail)
      .finally(() => setBusy(false));
  };

  const addCollection = () => {
    if (!api || !siteId || !newName.trim() || busy) return;
    setBusy(true);
    setErrors({});
    api
      .createCollection(siteId, newName.trim())
      .then(
        (c) => {
          setCollections((rows) => [...rows, c]);
          setCollectionId(c.id);
          setNewName('');
          setAddingCollection(false);
        },
        showErr,
      )
      .finally(() => setBusy(false));
  };

  const openListedPage = (id: string) => {
    if (id === currentPageId) return;
    const open = host().openPage;
    if (open) open(id, 'push').catch((e: unknown) => showErr(e));
  };

  const savePageEdit = () => {
    if (!api || !pageEdit || busy) return;
    setBusy(true);
    setErrors({});
    api
      .patchPage(pageEdit.id, { title: pageEdit.title, slug: pageEdit.slug })
      .then((row) => {
        setPages((rows) => rows.map((p) => (p.id === row.id ? row : p)));
        const doc = host().store;
        const open = doc.getState();
        if (open.page?.id === row.id) {
          open.page.name = row.title;
          doc.select(open.selection); // notify; load() would drop undo
        }
        setPageEdit(null);
      }, showErr)
      .finally(() => setBusy(false));
  };

  const moveToTrash = (page: PageRow) => {
    if (!api || busy) return;
    setBusy(true);
    setErrors({});
    const url = './live.js';
    const live: Promise<typeof import('../../pages/Live')> =
      import.meta.env.DEV ? import('../../pages/Live') : import(/* @vite-ignore */ url);
    live
      .then((m) => m.leave(page.id, 'trash', siteId, page.title))
      .then((go) =>
        go
          ? change(api, siteId, 'delete', 'page.trash', page.id, undefined, (via) => via.trashPage(page.id))
          : undefined,
      )
      .then((done) => {
        if (!done) return;
        setPages((rows) => rows.filter((p) => p.id !== page.id));
        setTrashed((rows) => [page, ...rows]);
        setPageEdit(null);
        if (page.id === currentPageId) {
          const next = pages.find((p) => p.id !== page.id);
          const open = host().openPage;
          if (open) open(next?.id ?? null, 'replace').catch((e: unknown) => showErr(e));
        }
      })
      .catch(showErr)
      .finally(() => setBusy(false));
  };

  const restoreTrashed = (page: PageRow) => {
    if (!api || busy) return;
    setBusy(true);
    setErrors({});
    api
      .restorePage(page.id)
      .then((row) => {
        setTrashed((rows) => rows.filter((p) => p.id !== page.id));
          if (row) setPages((rows) => [...rows, row].sort((a, b) => (a.slug < b.slug ? -1 : 1)));
          setRestored(row?.title ?? page.title);
      }, showErr)
      .finally(() => setBusy(false));
  };

  const purgeTrashed = (page: PageRow) => {
    if (!api || busy || !confirm(`Delete “${page.title}” forever, with its saved versions and comments? This cannot be undone.`)) return;
    setBusy(true);
    setErrors({});
    api
      .purgePage(page.id)
      .then(() => setTrashed((rows) => rows.filter((p) => p.id !== page.id)), showErr)
      .finally(() => setBusy(false));
  };

  const renameCollection = () => {
    if (!api || !collection || !collectionEdit.trim() || busy) return;
    setBusy(true);
    setErrors({});
    api
      .patchCollection(collection.id, { name: collectionEdit.trim() })
      .then((saved) => {
        setCollections((rows) => rows.map((c) => (c.id === saved.id ? saved : c)));
        setCollectionEdit('');
      }, showErr)
      .finally(() => setBusy(false));
  };

  const removeCollection = () => {
    if (!api || !collection || busy) return;
    setBusy(true);
    setErrors({});
    const id = collection.id;
    change(api, siteId, 'manageSchema', 'collection.delete', id, undefined, (via) => via.deleteCollection(id))
      .then((done) => {
        if (!done) return;
        setCollections((rows) => rows.filter((c) => c.id !== id));
        setCollectionId((cur) => (cur === id ? null : cur));
        setItems([]);
        setConfirmCollection(false);
        setCollectionEdit('');
      }, showErr)
      .finally(() => setBusy(false));
  };

  const setCollectionFields = (id: string, fields: Field[]) => {
    setCollections((rows) => rows.map((c) => (c.id === id ? { ...c, fields } : c)));
  };

  const openNewField = () => {
    setAddingCollection(false);
    setRemoving(null);
    setErrors({});
    setFieldDraft({ name: '', key: '', type: 'text', required: false, autoKey: true });
    setFieldForm({ mode: 'create' });
  };

  const openEditField = (field: Field) => {
    setAddingCollection(false);
    setRemoving(null);
    setErrors({});
    setFieldDraft({ name: field.name, key: field.key, type: field.type, required: field.required, autoKey: false });
    setFieldForm({ mode: 'edit', field });
  };

  const submitField = () => {
    if (!api || !collection || !fieldForm || busy) return;
    setBusy(true);
    setErrors({});
    const done = (field: Field) => {
      const fields =
        fieldForm.mode === 'create'
          ? [...collection.fields, field]
          : collection.fields.map((f) => (f.id === field.id ? field : f));
      setCollectionFields(collection.id, fields);
      setFieldForm(null);
    };
    if (fieldForm.mode === 'create') {
      api
        .createField(collection.id, {
          name: fieldDraft.name.trim(),
          key: fieldDraft.key.trim() || undefined,
          type: fieldDraft.type,
          required: fieldDraft.required,
        })
        .then(done, showErr)
        .finally(() => setBusy(false));
    } else {
      api
        .patchField(fieldForm.field.id, {
          name: fieldDraft.name.trim(),
          key: fieldDraft.key.trim(),
          type: fieldDraft.type,
          required: fieldForm.field.key === nameKey ? true : fieldDraft.required,
        })
        .then(done, showErr)
        .finally(() => setBusy(false));
    }
  };

  const removeField = (field: Field) => {
    if (!api || !collection || busy) return;
    setBusy(true);
    setErrors({});
    change(api, siteId, 'manageSchema', 'field.delete', field.id, undefined, (via) => via.deleteField(field.id))
      .then((done) => {
        if (!done) return;
        setCollectionFields(
          collection.id,
          collection.fields.filter((f) => f.id !== field.id),
        );
        setItems((rows) =>
          rows.map((item) => {
            const without = ({ [field.key]: _, ...data }: ItemData) => data;
            return { ...item, data: without(item.data), live: item.live && { ...item.live, data: without(item.live.data) } };
          }),
        );
        setRemoving(null);
        if (fieldForm && fieldForm.mode === 'edit' && fieldForm.field.id === field.id) setFieldForm(null);
      }, showErr)
      .finally(() => setBusy(false));
  };

  const schemaLocked = items.length > 0 || itemsAfter !== null;

  if (!api) return <p class="slot-label">Content</p>;

  if (sheet) {
    const fields = sheet.collection.fields;
    const { item, slug, status, data } = sheet;
    const key = titleKey(sheet.collection);
    const setData = (field: string, v: DataValue) => {
      const before = dataValue(data, key);
      const auto = !item && (!slug || slug === slugify(typeof before === 'string' ? before : ''));
      setSheet({
        ...sheet,
        data: { ...data, [field]: v },
        slug: auto && field === key && typeof v === 'string' ? slugify(v) : slug,
      });
    };
    return (
      <div class="content-panel" role="dialog" aria-labelledby="content-sheet-title">
        <div class="content-head">
          <h2 id="content-sheet-title">{item ? 'Edit item' : 'New item'}</h2>
          <button type="button" class="content-link" onClick={() => { if (unsaved.mayClose()) openSheet(null); }}>
            Back
          </button>
        </div>
        {errors._ && <p role="alert">{errors._}</p>}
        {notice && <p role="status">{notice}</p>}
        {theirs && (
          <div class="content-actions">
            <span>
              You both changed:{' '}
              {theirs.both.map((f) => (f === '$slug' ? 'Slug' : (fields.find((x) => x.key === f)?.name ?? f))).join(', ')}
            </span>
            <button type="button" disabled={busy} onClick={() => submitSheet(theirs.item.revision)}>
              Keep mine
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                keepItem(theirs.item);
                openSheet(sheetOf(sheet.collection, theirs.item));
              }}
            >
              Use theirs
            </button>
          </div>
        )}
        {fields.map((f) => (
          <FieldInput
            // Another item starts with its own undo history.
            key={`${item?.id ?? ''}-${f.id}`}
            field={f}
            value={dataValue(data, f.key)}
            disabled={!canEdit}
            error={errors[f.key] ?? null}
            onChange={(v) => setData(f.key, v)}
            onUploading={(n) => setUploading((all) => ({ ...all, [f.key]: n }))}
          />
        ))}
        <label class="field">
          Slug
          <input
            value={slug}
            disabled={!canEdit}
            required={!!item}
            placeholder={item ? undefined : 'Made from the title'}
            aria-invalid={errors.slug ? true : undefined}
            onInput={(e) => setSheet({ ...sheet, slug: e.currentTarget.value })}
          />
          {errors.slug && <span role="alert">{errors.slug}</span>}
        </label>
        <label class="field">
          Status
          <select
            value={status}
            disabled={!canEdit}
            onChange={(e) => {
              const v = e.currentTarget.value;
              if (v === 'draft' || v === 'published') setSheet({ ...sheet, status: v });
            }}
          >
            <option value="draft">draft</option>
            <option value="published">published</option>
          </select>
        </label>
        {item && isAhead(item) && status === 'published' && (
          <p class="content-muted">This item has changes that visitors do not see yet. Saving publishes them.</p>
        )}
        {canEdit && (
          <div class="content-actions">
            <button type="button" class="btn-ai" disabled={busy || Object.values(uploading).some(Boolean)} onClick={() => submitSheet()}>
              {item ? 'Save' : 'Create'}
            </button>
            {item && (
              <>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    if (busy || !unsaved.mayClose()) return;
                    setBusy(true);
                    api
                      .duplicateItem(item.id)
                      .then((copy) => {
                        keepItem(copy);
                        openSheet(sheetOf(sheet.collection, copy));
                      }, showErr)
                      .finally(() => setBusy(false));
                  }}
                >
                  Duplicate
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    if (busy || !confirm('Move this item to the trash?')) return;
                    setBusy(true);
                    const { id } = item;
                    change(api, siteId, 'delete', 'item.delete', id, undefined, (via) => via.deleteItem(id))
                      .then((done) => {
                        if (!done) return;
                        setItems((rows) => rows.filter((r) => r.id !== id));
                        openSheet(null);
                      }, showErr)
                      .finally(() => setBusy(false));
                  }}
                >
                  Delete
                </button>
              </>
            )}
          </div>
        )}
      </div>
    );
  }

  return (
    <div class="content-panel">
      {loadError && <p class="load-error" role="alert">{loadError}</p>}
      {errors._ && <p role="alert">{errors._}</p>}

      {!collectionsOnly && <section>
        <h2>Pages</h2>
        {pages.length === 0 ? (
          <p class="slot-label">No pages</p>
        ) : (
          <ul class="content-list">
            {pages.map((p) => (
              <li key={p.id}>
                {pageEdit?.id === p.id ? (
                  <form
                    class="content-actions"
                    onSubmit={(e) => {
                      e.preventDefault();
                      savePageEdit();
                    }}
                  >
                    <label class="field">
                      Title
                      <input
                        aria-label={`Rename ${p.title}`}
                        value={pageEdit.title}
                        onInput={(e) => setPageEdit({ ...pageEdit, title: e.currentTarget.value })}
                      />
                    </label>
                    <label class="field">
                      Slug
                      <input
                        aria-label={`Slug for ${p.title}`}
                        value={pageEdit.slug}
                        onInput={(e) => setPageEdit({ ...pageEdit, slug: e.currentTarget.value })}
                      />
                    </label>
                    <button type="submit" class="content-link" disabled={busy}>
                      Save
                    </button>
                    <button type="button" class="content-link" onClick={() => setPageEdit(null)}>
                      Cancel
                    </button>
                  </form>
                ) : (
                  <>
                    <button
                      type="button"
                      class="content-link"
                      aria-current={p.id === currentPageId ? 'page' : undefined}
                      onClick={() => openListedPage(p.id)}
                    >
                      {p.title}
                    </button>
                    <span class="content-muted">{p.slug ? `/${p.slug}` : '/'}</span>
                    {canEdit && (
                      <span class="content-tools">
                        <button
                          type="button"
                          class="content-link"
                          aria-label={`Rename ${p.title}`}
                          onClick={() => setPageEdit({ id: p.id, title: p.title, slug: p.slug })}
                        >
                          Edit
                        </button>
                        <button type="button" class="content-link" aria-label={`Move ${p.title} to trash`} onClick={() => moveToTrash(p)}>
                          Trash
                        </button>
                      </span>
                    )}
                  </>
                )}
              </li>
            ))}
          </ul>
        )}
        {pagesAfter && siteId && (
          <button
            type="button"
            class="content-link"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              api
                .listPages(siteId, pagesAfter)
                .then((page) => {
                  setPages((rows) => appendById(rows, page.pages));
                  setPagesAfter(page.next_after);
                }, showErr)
                .finally(() => setBusy(false));
            }}
          >
            Load more
          </button>
        )}
      </section>}

      {restored && <p role="status">“{restored}” is back as a draft. Visitors see it once you publish it.</p>}
      {!collectionsOnly && trashed.length > 0 && (
        <section>
          <h2>Trash</h2>
          <ul class="content-list">
            {trashed.map((p) => (
              <li key={p.id}>
                <span>{p.title}</span>
                <span class="content-muted">{p.slug.startsWith('template:') ? 'Item template' : `/${p.slug}`}</span>
                {can('delete') && (
                  <span class="content-tools">
                    <button type="button" class="content-link" aria-label={`Restore ${p.title}`} onClick={() => restoreTrashed(p)}>
                      Restore
                    </button>
                    {can('purge') && (
                      <button
                        type="button"
                        class="content-link"
                        aria-label={`Permanently delete ${p.title}`}
                        onClick={() => purgeTrashed(p)}
                      >
                        Delete forever
                      </button>
                    )}
                  </span>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}

      <section>
        <div class="content-head">
          <h2>{collectionsOnly ? 'Your collections' : 'Collections'}</h2>
          {schema && (
            <button type="button" class="content-link" onClick={() => setAddingCollection(true)}>
              New collection
            </button>
          )}
        </div>
        {addingCollection && (
          <form
            class="content-actions"
            onSubmit={(e) => {
              e.preventDefault();
              addCollection();
            }}
          >
            <label class="field">
              Name
              <input aria-label="Collection name" value={newName} onInput={(e) => setNewName(e.currentTarget.value)} />
              {(errors.name || errors.slug) && <span role="alert">{errors.name || errors.slug}</span>}
            </label>
            <button type="submit" class="btn-ai" disabled={busy}>
              Create
            </button>
          </form>
        )}
        {collections.length === 0 ? (
          <p class="slot-label">No collections</p>
        ) : (
          <div class="content-pills">
            {collections.map((c) => (
              <button
                key={c.id}
                type="button"
                aria-pressed={c.id === collectionId}
                onClick={() => setCollectionId(c.id)}
              >
                {c.name}
              </button>
            ))}
          </div>
        )}
        {collection && <PageDesign collection={collection} />}
        {collection && schema && (
          <div class="content-actions">
            <label class="field">
              Rename
              <input
                aria-label="Rename collection"
                value={collectionEdit}
                onInput={(e) => setCollectionEdit(e.currentTarget.value)}
              />
            </label>
            <button type="button" class="content-link" disabled={busy} onClick={renameCollection}>
              Save name
            </button>
            {confirmCollection ? (
              <button type="button" class="content-link" aria-label={`Confirm delete ${collection.name}`} onClick={removeCollection}>
                Confirm delete
              </button>
            ) : (
              <button type="button" class="content-link" aria-label={`Delete ${collection.name}`} onClick={() => setConfirmCollection(true)}>
                Delete collection
              </button>
            )}
          </div>
        )}
      </section>

      {collection && (
        <section>
          <div class="content-head">
            <h2>Fields</h2>
            {schema && (
              <button type="button" class="content-link" onClick={openNewField}>
                New field
              </button>
            )}
          </div>
          {fieldForm && schema && (
            <div class="content-actions">
              <label class="field">
                Name
                <input
                  value={fieldDraft.name}
                  aria-invalid={errors.name ? true : undefined}
                  onInput={(e) => {
                    const name = e.currentTarget.value;
                    setFieldDraft((d) => ({
                      ...d,
                      name,
                      key: d.autoKey ? fieldKey(name) : d.key,
                    }));
                  }}
                />
                {errors.name && <span role="alert">{errors.name}</span>}
              </label>
              <label class="field">
                Key
                <input
                  value={fieldDraft.key}
                  disabled={fieldForm.mode === 'edit' && (schemaLocked || fieldForm.field.key === nameKey)}
                  aria-invalid={errors.key ? true : undefined}
                  onInput={(e) => {
                    const key = e.currentTarget.value;
                    setFieldDraft((d) => ({ ...d, key, autoKey: false }));
                  }}
                />
                {errors.key && <span role="alert">{errors.key}</span>}
              </label>
              <label class="field">
                Type
                <select
                  value={fieldDraft.type}
                  disabled={fieldForm.mode === 'edit' && schemaLocked}
                  aria-invalid={errors.type ? true : undefined}
                  onChange={(e) => {
                    const type = e.currentTarget.value;
                    if (isFieldType(type)) setFieldDraft((d) => ({ ...d, type }));
                  }}
                >
                  {[...new Set([...FIELD_TYPES, fieldDraft.type])].map((t) => (
                    <option key={t} value={t}>
                      {t}
                    </option>
                  ))}
                </select>
                {errors.type && <span role="alert">{errors.type}</span>}
              </label>
              <label class="field">
                <span>
                  <input
                    type="checkbox"
                    checked={fieldForm.mode === 'edit' && fieldForm.field.key === nameKey ? true : fieldDraft.required}
                    disabled={fieldForm.mode === 'edit' && fieldForm.field.key === nameKey}
                    onInput={(e) => setFieldDraft((d) => ({ ...d, required: e.currentTarget.checked }))}
                  />{' '}
                  Required
                </span>
                {errors.required && <span role="alert">{errors.required}</span>}
              </label>
              <button type="button" class="btn-ai" disabled={busy} onClick={submitField}>
                {fieldForm.mode === 'create' ? 'Add field' : 'Save field'}
              </button>
              {fieldForm.mode === 'edit' && schemaLocked && (
                <p class="content-muted">Type and key can't change while this collection has items.</p>
              )}
            </div>
          )}
          {collection.fields.length === 0 ? (
            <p class="slot-label">No fields</p>
          ) : (
            <ul class="content-list">
              {collection.fields.map((f) => (
                <li key={f.id}>
                  <span>{f.name}</span>
                  <span class="content-muted">
                    {f.key} · {f.type}
                    {f.required ? ' · required' : ''}
                    {schema && (
                      <>
                        {' '}
                        <button type="button" class="content-link" aria-label={`Edit ${f.name}`} onClick={() => openEditField(f)}>
                          Edit
                        </button>
                        {f.key !== nameKey && (
                          <>
                            {' '}
                            {removing === f.id ? (
                              <button
                                type="button"
                                class="content-link"
                                aria-label={`Confirm remove ${f.name}`}
                                onClick={() => removeField(f)}
                              >
                                Confirm remove
                              </button>
                            ) : (
                              <button type="button" class="content-link" aria-label={`Remove ${f.name}`} onClick={() => setRemoving(f.id)}>
                                Remove
                              </button>
                            )}
                          </>
                        )}
                      </>
                    )}
                  </span>
                </li>
              ))}
            </ul>
          )}
          {removing && <p class="content-muted">Removes this field and deletes its value from every item.</p>}
        </section>
      )}

      {collection && (
        <section>
          <div class="content-head">
            <h2>Items</h2>
            {canEdit && (
              <button type="button" class="content-link" onClick={openCreate}>
                New item
              </button>
            )}
          </div>
          {items.length === 0 ? (
            <p class="slot-label">No items</p>
          ) : (
            <Table class="content-table" caption="Items">
              <thead>
                <tr>
                  <th scope="col">Title</th>
                  <th scope="col">Slug</th>
                  <th scope="col">Status</th>
                  <th scope="col">Updated</th>
                </tr>
              </thead>
              <tbody>
                {items.map((item) => (
                  <ItemRow
                    key={item.id}
                    api={api}
                    siteId={siteId}
                    item={item}
                    collection={collection}
                    canEdit={canEdit}
                    error={rowErrors[item.id] ?? null}
                    onSaved={(saved) => {
                      setItems((rows) => rows.map((r) => (r.id === saved.id ? saved : r)));
                      setRowErrors((errs) => {
                        if (!Object.hasOwn(errs, saved.id)) return errs;
                        const next = { ...errs };
                        delete next[saved.id];
                        return next;
                      });
                    }}
                    onOpen={() => openSheet(sheetOf(collection, item))}
                    onError={(message) => setRowErrors((errs) => ({ ...errs, [item.id]: message }))}
                  />
                ))}
              </tbody>
            </Table>
          )}
          {itemsAfter && (
            <button
              type="button"
              class="content-link"
              disabled={busy}
              onClick={() => {
                setBusy(true);
                api
                  .listItems(collection.id, itemsAfter)
                  .then((page) => {
                    setItems((rows) => appendById(rows, page.items));
                    setItemsAfter(page.next_after);
                  }, showErr)
                  .finally(() => setBusy(false));
              }}
            >
              Load more
            </button>
          )}
        </section>
      )}
    </div>
  );
}
