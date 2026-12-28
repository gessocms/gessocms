import { manage } from './manage.js';
import { at, each, filters, orNothing, requests, type Options } from './request.js';
import type { AnyContent, Expand, Item, ListOptions, LiveOptions, Page, PageLine, Part, Preview, Slug } from './types.js';

export { GessoError, type Options } from './request.js';
export type { Write } from './manage.js';
export type * from './types.js';

/**
 * The content of a site. What is online needs no key; `manage` does.
 *
 *     const gesso = createClient<Content>({ url: 'https://www.example.com' });
 *     const { data } = await gesso.items('posts', { sort: '-publishedAt', limit: 10 });
 *
 * `Content` is in the file that `gesso types` writes.
 */
export function createClient<C = AnyContent>(options: Options) {
  const ask = requests(options, '/api/v1', false);
  const pages = (query: ListOptions = {}): Promise<Part<PageLine>> => ask('GET', '/pages', { query: { ...query } });
  type Asked<S extends Slug<C>, E extends string> = LiveOptions<C, S> & { expand?: readonly E[] };
  const items = <S extends Slug<C>, E extends Expand<C, S> = never>(slug: S, { filter, anyOf = [], expand, ...query }: Asked<S, E> = {}): Promise<Part<Item<C, S, E>>> =>
    ask('GET', at('collections', slug, 'items'), {
      query: { ...query, expand: expand?.join(','), ...filters(filter), ...Object.assign({}, ...anyOf.map((group, i) => filters(group, `anyOf[${i + 1}]`))) },
    });

  return {
    /** Pages that are online. */
    pages,
    allPages: (query: ListOptions = {}) => each<PageLine>((cursor) => pages({ limit: 100, ...query, cursor: cursor ?? query.cursor })),
    /** A page by its path, or `undefined`. The home page is `/`. */
    async page(path: string): Promise<Page | undefined> {
      const slug = path.replace(/^\/+|\/+$/g, '') || 'index';
      return (await orNothing(ask<{ data: Page }>('GET', '/pages' + at(...slug.split('/')))))?.data;
    },
    /** Items of a collection that are online. `expand` puts whole items and files where otherwise is an id. */
    items,
    allItems: <S extends Slug<C>, E extends Expand<C, S> = never>(slug: S, query: Asked<S, E> = {}) =>
      each<Item<C, S, E>>((cursor) => items<S, E>(slug, { limit: 100, ...query, cursor: cursor ?? query.cursor })),
    /** An item by its slug, or `undefined`. */
    async item<S extends Slug<C>, E extends Expand<C, S> = never>(slug: S, item: string, { expand }: { expand?: readonly E[] } = {}): Promise<Item<C, S, E> | undefined> {
      const asked = ask<{ data: Item<C, S, E> }>('GET', at('collections', slug, 'items', item), { query: { expand: expand?.join(',') } });
      return (await orNothing(asked))?.data;
    },
    /**
     * The draft behind a preview link, or `undefined`. `token` and `path` are
     * those that the link brought to your page. A link that has ended is a
     * {@link GessoError} with status 403.
     */
    async preview(token: string, { path, expand }: { path?: string | null; expand?: readonly string[] } = {}): Promise<Preview | undefined> {
      const asked = ask<{ data: Preview }>('GET', '/preview', { preview: token, query: { path, expand: expand?.join(',') } });
      return (await orNothing(asked))?.data;
    },
    /** Drafts, publishing and everything else that needs a key. */
    manage: manage<C>(requests(options, '/api/v1/manage', true)),
  };
}

export type Client<C = AnyContent> = ReturnType<typeof createClient<C>>;
