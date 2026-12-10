import { useEffect, useState } from 'preact/hooks';
import {
  createContent,
  isSimpleField,
  itemTitle,
  slugify,
  type Collection,
  type DataValue,
  type Field,
  type FieldError,
  type Item,
  type ItemData,
  type ItemStatus,
  type PageRow,
  type PatchOp,
} from './api';
import { fixtureCollections, fixtureItems, fixturePages, fixtureSites } from './fixtures';

const api = createContent({
  collections: fixtureCollections,
  items: fixtureItems,
  pages: fixturePages,
  sites: fixtureSites,
});

type Sheet =
  | { mode: 'create'; collection: Collection; slug: string; data: ItemData; status: ItemStatus }
  | { mode: 'edit'; collection: Collection; item: Item };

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

export function ContentPanel() {
  const [canEdit, setCanEdit] = useState(true);
  const [pages, setPages] = useState<PageRow[]>([]);
  const [collections, setCollections] = useState<Collection[]>([]);
  const [collectionId, setCollectionId] = useState<string | null>(null);
  const [items, setItems] = useState<Item[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [sheet, setSheet] = useState<Sheet | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [newName, setNewName] = useState('');
  const [addingCollection, setAddingCollection] = useState(false);
  const [siteId, setSiteId] = useState<string | null>(null);

  const collection = collections.find((c) => c.id === collectionId) ?? null;

  const loadAll = () => {
    let cancelled = false;
    setLoadError(null);
    Promise.all([api.canEdit(), api.listSites()])
      .then(([edit, sites]) => {
        if (cancelled) return;
        setCanEdit(edit);
        const site = sites[0];
        if (!site) {
          setSiteId(null);
          setPages([]);
          setCollections([]);
          return;
        }
        setSiteId(site.id);
        return Promise.all([api.listPages(site.id), api.listCollections(site.id)]).then(([p, c]) => {
          if (cancelled) return;
          setPages(p);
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
  };

  useEffect(loadAll, []);

  useEffect(() => {
    if (!collectionId) {
      setItems([]);
      return;
    }
    let cancelled = false;
    api.listItems(collectionId).then(
      (rows) => {
        if (!cancelled) setItems(rows);
      },
      () => {
        if (!cancelled) setLoadError("Couldn't load items.");
      },
    );
    return () => {
      cancelled = true;
    };
  }, [collectionId]);

  const showErr = (e: unknown) => {
    const fe = errField(e);
    if (!fe) {
      setErrors({ _: "Couldn't save." });
      return;
    }
    if (fe.status === 403) setErrors({ _: "You can't edit this." });
    else if (fe.field) setErrors({ [fe.field]: fe.message });
    else setErrors({ _: fe.message });
  };

  const saveInline = (item: Item, patch: { slug?: string; status?: ItemStatus; prop?: string; value?: DataValue }) => {
    if (!canEdit) return;
    const done = (saved: Item) => setItems((rows) => rows.map((r) => (r.id === saved.id ? saved : r)));
    if (patch.prop !== undefined) {
      const op: PatchOp = { op: 'set', id: item.id, prop: patch.prop, value: patch.value ?? null };
      api.patchItem(item.id, { patch: [op] }).then(done, showErr);
      return;
    }
    api.patchItem(item.id, { slug: patch.slug, status: patch.status }).then(done, showErr);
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
    if (!sheet || busy) return;
    setBusy(true);
    setErrors({});
    const done = (item: Item) => {
      setItems((rows) => {
        const rest = rows.filter((r) => r.id !== item.id);
        return [...rest, item].sort((a, b) => (a.slug < b.slug ? -1 : 1));
      });
      setSheet(null);
    };
    const fail = (e: unknown) => {
      setBusy(false);
      showErr(e);
    };
    if (sheet.mode === 'create') {
      const slug = sheet.slug || slugify(String(sheet.data.title ?? ''));
      api.createItem(sheet.collection.id, slug, sheet.data, sheet.status).then(done, fail).finally(() => setBusy(false));
    } else {
      api
        .patchItem(sheet.item.id, { slug: sheet.item.slug, status: sheet.item.status, data: sheet.item.data })
        .then(done, fail)
        .finally(() => setBusy(false));
    }
  };

  const addCollection = () => {
    if (!siteId || !newName.trim() || busy) return;
    setBusy(true);
    setErrors({});
    api.createCollection(siteId, newName.trim()).then(
      (c) => {
        setCollections((rows) => [...rows, c]);
        setCollectionId(c.id);
        setNewName('');
        setAddingCollection(false);
      },
      showErr,
    ).finally(() => setBusy(false));
  };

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
        const auto = !sheet.slug || sheet.slug === slugify(String(sheet.data.title ?? ''));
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
          <button type="button" class="content-link" onClick={() => setSheet(null)}>
            Back
          </button>
        </div>
        {errors._ && <p role="alert">{errors._}</p>}
        {fields.map((f) => (
          <FieldInput
            key={f.id}
            field={f}
            value={data[f.key]}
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
                  onClick={() =>
                    api.duplicateItem(sheet.item.id).then((item) => {
                      setItems((rows) => [...rows, item].sort((a, b) => (a.slug < b.slug ? -1 : 1)));
                      setSheet({ mode: 'edit', collection: sheet.collection, item });
                    }, showErr)
                  }
                >
                  Duplicate
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    api.deleteItem(sheet.item.id).then(() => {
                      setItems((rows) => rows.filter((r) => r.id !== sheet.item.id));
                      setSheet(null);
                    }, showErr)
                  }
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

      <section>
        <h2>Pages</h2>
        {pages.length === 0 ? (
          <p class="slot-label">No pages</p>
        ) : (
          <ul class="content-list">
            {pages.map((p) => (
              <li key={p.id}>
                <span>{p.title}</span>
                <span class="content-muted">{p.slug ? `/${p.slug}` : '/'}</span>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section>
        <div class="content-head">
          <h2>Collections</h2>
          {canEdit && (
            <button type="button" class="content-link" onClick={() => setAddingCollection(true)}>
              New collection
            </button>
          )}
        </div>
        {addingCollection && (
          <div class="content-actions">
            <label class="field">
              Name
              <input value={newName} onInput={(e) => setNewName(e.currentTarget.value)} />
              {errors.name && <span role="alert">{errors.name}</span>}
            </label>
            <button type="button" class="btn-ai" disabled={busy} onClick={addCollection}>
              Create
            </button>
          </div>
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
      </section>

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
            <table class="content-table">
              <caption class="sr-only">Items</caption>
              <thead>
                <tr>
                  <th>Title</th>
                  <th>Slug</th>
                  <th>Status</th>
                  <th>Updated</th>
                </tr>
              </thead>
              <tbody>
                {items.map((item) => (
                  <tr key={item.id} aria-label={itemTitle(item)}>
                    <td>
                      {canEdit && collection.fields.some((f) => f.key === 'title' && isSimpleField(f.type)) ? (
                        <input
                          aria-label={`title, ${item.slug}`}
                          value={typeof item.data.title === 'string' ? item.data.title : ''}
                          onInput={(e) => {
                            const value = e.currentTarget.value;
                            setItems((rows) =>
                              rows.map((r) => (r.id === item.id ? { ...r, data: { ...r.data, title: value } } : r)),
                            );
                          }}
                          onBlur={(e) => saveInline(item, { prop: 'title', value: e.currentTarget.value })}
                        />
                      ) : (
                        itemTitle(item)
                      )}
                    </td>
                    <td>
                      {canEdit ? (
                        <input
                          aria-label={`slug, ${item.slug}`}
                          value={item.slug}
                          onInput={(e) => {
                            const value = e.currentTarget.value;
                            setItems((rows) => rows.map((r) => (r.id === item.id ? { ...r, slug: value } : r)));
                          }}
                          onBlur={(e) => saveInline(item, { slug: e.currentTarget.value })}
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
                            if (v === 'draft' || v === 'published') saveInline(item, { status: v });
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
                      <button
                        type="button"
                        class="content-link"
                        aria-label={`Open ${itemTitle(item)}`}
                        onClick={() => {
                          setErrors({});
                          setSheet({ mode: 'edit', collection, item: { ...item, data: { ...item.data } } });
                        }}
                      >
                        Open
                      </button>
                      <span> {formatUpdated(item.updated_at)}</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </section>
      )}
    </div>
  );
}
