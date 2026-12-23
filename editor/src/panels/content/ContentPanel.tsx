import { Table } from '../../ui/controls';
import { Component } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import '../../nav';
import { withApproval, type ChangeKind } from '../../pages/approvals';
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
  slugify,
  type Collection,
  type ContentApi,
  type DataValue,
  type Field,
  type FieldError,
  type FieldType,
  type Item,
  type ItemData,
  type ItemStatus,
  type PageRow,
  type PatchOp,
} from './api';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
}

type FieldForm = { mode: 'create' } | { mode: 'edit'; field: Field };
type FieldDraft = { name: string; key: string; type: FieldType; required: boolean; autoKey: boolean };

type Sheet =
  | { mode: 'create'; collection: Collection; slug: string; data: ItemData; status: ItemStatus }
  | { mode: 'edit'; collection: Collection; item: Item };

const itemId = (sheet: Sheet) => (sheet.mode === 'edit' ? sheet.item.id : '');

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
      return { status: o.status, message: o.message, field: typeof o.field === 'string' ? o.field : null };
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
}: {
  field: Field;
  value: DataValue | undefined;
  disabled: boolean;
  error: string | null;
  onChange: (v: DataValue) => void;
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
  if (field.type === 'richtext') {
    return (
      <label class="field">
        {name}
        <textarea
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

type ItemPatch = { slug?: string; status?: ItemStatus; data?: ItemData; patch?: PatchOp[] };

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

/** A draft is saved at once. What visitors see, or are about to see, may need an approval. */
function saveItem(api: ContentApi, siteId: string | null, item: Item, body: ItemPatch) {
  const live = item.status === 'published' || body.status === 'published';
  return change(api, siteId, live ? 'publish' : 'edit', 'item.update', item.id, body, (via) =>
    via.patchItem(item.id, body),
  );
}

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
  const titleValue = dataValue(item.data, 'title');
  const savedTitle = typeof titleValue === 'string' ? titleValue : '';
  const [title, setTitle] = useState(savedTitle);
  const [slug, setSlug] = useState(item.slug);
  useEffect(() => {
    setTitle(savedTitle);
    setSlug(item.slug);
  }, [item, savedTitle]);

  const save = (body: ItemPatch, revert: () => void) => {
    saveItem(api, siteId, item, body).then(
      (saved) => (saved ? onSaved(saved.value) : revert()),
      (e: unknown) => {
        revert();
        onError(e instanceof Error ? e.message : (errField(e)?.message ?? "Couldn't save."));
      },
    );
  };

  const titleField = collection.fields.find((f) => f.key === 'title' && isSimpleField(f.type));
  return (
    <tr aria-label={itemTitle(item)}>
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
              const op: PatchOp = { op: 'set', id: item.id, prop: 'title', value };
              save({ patch: [op] }, () => setTitle(savedTitle));
            }}
          />
        ) : (
          itemTitle(item)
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
      </td>
      <td class="content-muted">
        <button type="button" class="content-link" aria-label={`Open ${itemTitle(item)}`} onClick={onOpen}>
          Open
        </button>
        <span> {formatUpdated(item.updated_at)}</span>
        {error && <span role="alert"> {error}</span>}
      </td>
    </tr>
  );
}

class ItemRow extends Component<ItemRowProps> {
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
  const [busy, setBusy] = useState(false);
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
    else if (fe.field) setErrors({ [fe.field]: fe.message });
    else setErrors({ _: fe.message });
  };

  const openCreate = () => {
    if (!collection) return;
    setErrors({});
    setSheet({
      mode: 'create',
      collection,
      slug: '',
      data: emptyData(collection.fields),
      status: 'draft',
    });
  };

  const submitSheet = () => {
    if (!sheet || busy || !api) return;
    setBusy(true);
    setErrors({});
    const done = (result?: { value: Item }) => {
      if (result) {
        const item = result.value;
        setItems((rows) => {
          const rest = rows.filter((r) => r.id !== item.id);
          return [...rest, item].sort((a, b) => (a.slug < b.slug ? -1 : 1));
        });
      }
      setSheet(null);
    };
    const fail = (e: unknown) => {
      setBusy(false);
      showErr(e);
    };
    if (sheet.mode === 'create') {
      const title = dataValue(sheet.data, 'title');
      const slug = sheet.slug || slugify(typeof title === 'string' ? title : '');
      const { collection: into, data, status } = sheet;
      change(api, siteId, status === 'published' ? 'publish' : 'edit', 'item.create', into.id, { slug, data, status }, (via) =>
        via.createItem(into.id, slug, data, status),
      )
        .then(done, fail)
        .finally(() => setBusy(false));
    } else {
      const { slug, status, data } = sheet.item;
      // The status that counts is the saved one, not the one chosen in the form.
      const saved = items.find((row) => row.id === sheet.item.id) ?? sheet.item;
      saveItem(api, siteId, saved, { slug, status, data })
        .then(done, fail)
        .finally(() => setBusy(false));
    }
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
        setPages((rows) => [...rows, row].sort((a, b) => (a.slug < b.slug ? -1 : 1)));
        setRestored(row.title);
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
          required: fieldForm.field.key === 'title' ? true : fieldDraft.required,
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
            if (!Object.hasOwn(item.data, field.key)) return item;
            const data = { ...item.data };
            delete data[field.key];
            return { ...item, data };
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
    const slug = sheet.mode === 'create' ? sheet.slug : sheet.item.slug;
    const status = sheet.mode === 'create' ? sheet.status : sheet.item.status;
    const data = sheet.mode === 'create' ? sheet.data : sheet.item.data;
    const setSlug = (v: string) =>
      setSheet(sheet.mode === 'create' ? { ...sheet, slug: v } : { ...sheet, item: { ...sheet.item, slug: v } });
    const setStatus = (v: ItemStatus) =>
      setSheet(sheet.mode === 'create' ? { ...sheet, status: v } : { ...sheet, item: { ...sheet.item, status: v } });
    const setData = (key: string, v: DataValue) => {
      if (sheet.mode === 'create') {
        const next = { ...sheet.data, [key]: v };
        const prevTitle = dataValue(sheet.data, 'title');
        const auto = !sheet.slug || sheet.slug === slugify(typeof prevTitle === 'string' ? prevTitle : '');
        setSheet({
          ...sheet,
          data: next,
          slug: key === 'title' && auto && typeof v === 'string' ? slugify(v) : sheet.slug,
        });
      } else {
        setSheet({ ...sheet, item: { ...sheet.item, data: { ...sheet.item.data, [key]: v } } });
      }
    };
    return (
      <div class="content-panel" role="dialog" aria-labelledby="content-sheet-title">
        <div class="content-head">
          <h2 id="content-sheet-title">{sheet.mode === 'create' ? 'New item' : 'Edit item'}</h2>
          <button type="button" class="content-link" onClick={() => { if (unsaved.mayClose()) setSheet(null); }}>
            Back
          </button>
        </div>
        {errors._ && <p role="alert">{errors._}</p>}
        {fields.map((f) => (
          <FieldInput
            key={f.id}
            field={f}
            value={dataValue(data, f.key)}
            disabled={!canEdit}
            error={errors[f.key] ?? null}
            onChange={(v) => setData(f.key, v)}
          />
        ))}
        <label class="field">
          Slug
          <input
            value={slug}
            disabled={!canEdit}
            required
            aria-invalid={errors.slug ? true : undefined}
            onInput={(e) => setSlug(e.currentTarget.value)}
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
              if (v === 'draft' || v === 'published') setStatus(v);
            }}
          >
            <option value="draft">draft</option>
            <option value="published">published</option>
          </select>
        </label>
        {canEdit && (
          <div class="content-actions">
            <button type="button" class="btn-ai" disabled={busy} onClick={submitSheet}>
              {sheet.mode === 'create' ? 'Create' : 'Save'}
            </button>
            {sheet.mode === 'edit' && (
              <>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    if (busy || !unsaved.mayClose()) return;
                    setBusy(true);
                    api
                      .duplicateItem(sheet.item.id)
                      .then((item) => {
                        setItems((rows) => [...rows, item].sort((a, b) => (a.slug < b.slug ? -1 : 1)));
                        setSheet({ mode: 'edit', collection: sheet.collection, item });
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
                    if (busy || !confirm('Delete this item?')) return;
                    setBusy(true);
                    const { id } = sheet.item;
                    change(api, siteId, 'delete', 'item.delete', id, undefined, (via) => via.deleteItem(id))
                      .then((done) => {
                        if (!done) return;
                        setItems((rows) => rows.filter((r) => r.id !== sheet.item.id));
                        setSheet(null);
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
                <span class="content-muted">{p.slug ? `/${p.slug}` : '/'}</span>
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
                  disabled={fieldForm.mode === 'edit' && (schemaLocked || fieldForm.field.key === 'title')}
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
                  {FIELD_TYPES.map((t) => (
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
                    checked={fieldForm.mode === 'edit' && fieldForm.field.key === 'title' ? true : fieldDraft.required}
                    disabled={fieldForm.mode === 'edit' && fieldForm.field.key === 'title'}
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
                        {f.key !== 'title' && (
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
                    onOpen={() => {
                      setErrors({});
                      setSheet({ mode: 'edit', collection, item: { ...item, data: { ...item.data } } });
                    }}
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
