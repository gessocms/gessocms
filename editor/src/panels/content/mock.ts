import { fieldError, type Collection, type ContentApi, type PageRow, type Site } from './api';
import { t } from '../../words';

const PAGE = 50;

function pageSlice<T extends { slug: string }>(rows: T[], after: string | undefined, limit = PAGE): { rows: T[]; next_after: string | null } {
  const start = after ? rows.findIndex((r) => r.slug > after) : 0;
  if (after && start < 0) return { rows: [], next_after: null };
  const slice = rows.slice(start, start + limit);
  return { rows: slice, next_after: slice.length === limit ? slice[slice.length - 1].slug : null };
}

export function createMockContent(seed: { collections: Collection[]; pages: PageRow[]; sites: Site[] }): ContentApi {
  const sites = seed.sites.map((s) => ({ ...s }));
  const pages = seed.pages.map((p) => ({ ...p }));
  const trashed: PageRow[] = [];

  return {
    async listSites() {
      return sites.map((s) => ({ ...s }));
    },
    async listPages(siteId, after) {
      const listed = pages.filter((p) => p.site_id === siteId).sort((a, b) => (a.slug < b.slug ? -1 : a.slug > b.slug ? 1 : 0));
      const page = pageSlice(listed, after);
      return { pages: page.rows.map((p) => ({ ...p })), next_after: page.next_after };
    },
    async listTrashed(siteId) {
      return {
        pages: trashed.filter((p) => p.site_id === siteId).map((p) => ({ ...p })),
        next_after: null,
      };
    },
    async patchPage(id, body) {
      const page = pages.find((p) => p.id === id);
      if (!page) throw fieldError(404, t('panels.content.mock.not_found'), null);
      if (body.title !== undefined) {
        if (!body.title.trim()) throw fieldError(422, 'required', 'title');
        page.title = body.title.trim();
      }
      if (body.slug !== undefined) {
        if (pages.some((p) => p.slug === body.slug && p.id !== id)) {
          throw fieldError(409, t('panels.content.mock.a_page_with_this_slug'), 'slug');
        }
        page.slug = body.slug;
      }
      page.updated_at = Date.now();
      return { ...page };
    },
    async trashPage(id) {
      const i = pages.findIndex((p) => p.id === id);
      if (i < 0) throw fieldError(404, t('panels.content.mock.not_found'), null);
      trashed.push(pages[i]!);
      pages.splice(i, 1);
    },
    async restorePage(id) {
      const i = trashed.findIndex((p) => p.id === id);
      if (i < 0) throw fieldError(404, t('panels.content.mock.not_found'), null);
      const page = trashed[i]!;
      trashed.splice(i, 1);
      pages.push(page);
      return { ...page };
    },
    async purgePage(id) {
      const i = trashed.findIndex((p) => p.id === id);
      if (i < 0) throw fieldError(404, t('panels.content.mock.not_found'), null);
      trashed.splice(i, 1);
    },
    async listCollections(siteId) {
      return seed.collections.filter((c) => c.site_id === siteId).map((c) => ({ ...c }));
    },
  };
}
