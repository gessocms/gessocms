import { useEffect, useState } from 'preact/hooks';
import '../../nav';
import { collectionUrl } from '../../collections/model';
import { withApproval, type ChangeKind } from '../../pages/approvals';
import type { GessoHost } from '../../state';
import { can, type Permission } from '../../state/role';
import type { Node } from '../../state/types';
import { appendById, createHttpContent, type Collection, type ContentApi, type FieldError, type PageRow } from './api';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error('gesso not booted');
  return h;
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

/** Run a change that may need somebody's approval. Undefined: it was not made. */
function change<T>(
  api: ContentApi,
  siteId: string | null,
  permission: Permission,
  kind: ChangeKind,
  targetId: string,
  run: (api: ContentApi) => Promise<T>,
): Promise<{ value: T } | undefined> {
  return withApproval(permission, siteId ? { siteId, kind, targetId, change: undefined } : null, (headers) =>
    run(headers ? createHttpContent(headers) : api),
  );
}

/** Slugs of the collections that a page shows something of. */
export function shownOn(root: Node | undefined): Set<string> {
  const slugs = new Set<string>();
  const visit = (node: Node) => {
    if (node.binding) slugs.add(node.binding.collection);
    node.children.forEach(visit);
  };
  if (root) visit(root);
  return slugs;
}

export function ContentPanel() {
  const currentPageId = host().useDoc((s) => s.page?.id ?? null);
  const [api, setApi] = useState<ContentApi | null>(() => (import.meta.env.DEV ? null : createHttpContent()));
  const canEdit = can('edit');
  const [pages, setPages] = useState<PageRow[]>([]);
  const [pagesAfter, setPagesAfter] = useState<string | null>(null);
  const [collections, setCollections] = useState<Collection[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [siteId, setSiteId] = useState<string | null>(null);
  const [pageEdit, setPageEdit] = useState<{ id: string; title: string; slug: string } | null>(null);
  const [trashed, setTrashed] = useState<PageRow[]>([]);
  const [restored, setRestored] = useState('');
  const shown = host().useDoc((s) => [...shownOn(s.page?.root)].join());

  useEffect(() => {
    if (!import.meta.env.DEV) return;
    let live = true;
    Promise.all([import('./mock'), import('./fixtures')]).then(
      ([mock, fixtures]) => {
        if (!live) return;
        setApi(
          mock.createMockContent({
            collections: fixtures.fixtureCollections,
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
          api.listPages(site.id),
          api.listCollections(site.id),
          api.listTrashed(site.id),
        ]).then(([p, c, t]) => {
          if (cancelled) return;
          setPages(p.pages);
          setPagesAfter(p.next_after);
          setTrashed(t.pages);
          setCollections(c);
        });
      })
      .catch(() => {
        if (!cancelled) setLoadError("Couldn't load content.");
      });
    return () => {
      cancelled = true;
    };
  }, [api]);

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
          ? change(api, siteId, 'delete', 'page.trash', page.id, (via) => via.trashPage(page.id))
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
        setRestored(page.title);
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

  if (!api) return <p class="slot-label">Content</p>;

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
                        aria-invalid={errors.title ? true : undefined}
                        onInput={(e) => setPageEdit({ ...pageEdit, title: e.currentTarget.value })}
                      />
                      {errors.title && <span role="alert">{errors.title}</span>}
                    </label>
                    <label class="field">
                      Slug
                      <input
                        aria-label={`Slug for ${p.title}`}
                        value={pageEdit.slug}
                        aria-invalid={errors.slug ? true : undefined}
                        onInput={(e) => setPageEdit({ ...pageEdit, slug: e.currentTarget.value })}
                      />
                      {errors.slug && <span role="alert">{errors.slug}</span>}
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
                          onClick={() => {
                            setErrors({});
                            setPageEdit({ id: p.id, title: p.title, slug: p.slug });
                          }}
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
      </section>

      {restored && <p role="status">“{restored}” is back as a draft. Visitors see it once you publish it.</p>}
      {trashed.length > 0 && (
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
        <h2>Collections</h2>
        {collections.length === 0 ? (
          <p class="slot-label">No collections{can('manageSchema') && <>. <a class="content-link" href="?tab=Collections">Set one up</a></>}</p>
        ) : (
          <>
            <ul class="content-list">
              {collections.map((c) => (
                <li key={c.id}>
                  <a class="content-link" href={collectionUrl(c.id)}>{c.name}</a>
                  <span class="content-muted">
                    {shown.split(',').includes(c.slug) && 'On this page · '}
                    {(c.items ?? 0).toLocaleString()} {c.items === 1 ? 'item' : 'items'}
                  </span>
                </li>
              ))}
            </ul>
            <p class="slot-label content-note">Items and fields open in the content workspace. Your edits to this page are kept.</p>
          </>
        )}
      </section>
    </div>
  );
}
