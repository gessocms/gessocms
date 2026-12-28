import { at, each, filters, orNothing, type Ask, type Request } from './request.js';
import type {
  Checks, Collection, CollectionChange, Draft, DraftLine, DraftPage, Field, FieldChange, Form, ItemChange, ItemOptions, LibraryFile, ListOptions, Manifest, Me, Menu, MenuLink,
  Message, NewCollection, NewField, Page, PageChange, Part, Promoted, Redirect, Seo, Slug, Version, Went,
} from './types.js';

/** What a write can say about itself. */
export type Write = Pick<Ask, 'revision' | 'idempotencyKey'>;
type Once = Pick<Ask, 'idempotencyKey'>;
type Data<T> = { data: T };

const data = async <T>(asked: Promise<Data<T>>): Promise<T> => (await asked).data;

/** What pages and items have in common. `T` is the draft of one. */
function drafts<T>(ask: Request, of: (id: string) => string) {
  return {
    /** The draft by its id or slug, or `undefined`. */
    async get(id: string): Promise<T | undefined> {
      return (await orNothing(ask<Data<T>>('GET', of(id))))?.data;
    },
    restore: (id: string, how?: Once): Promise<T> => data(ask('POST', of(id) + '/restore', how)),
    /** What the editor would say before it goes online. */
    checks: (id: string): Promise<Checks> => data(ask('GET', of(id) + '/checks')),
    /** With `seen` of the checks nothing goes online that they did not look at. */
    publish: (id: string, { seen, ...how }: Write & { seen?: string } = {}): Promise<Went> => data(ask('POST', of(id) + '/publish', { ...how, body: { seen } })),
    unpublish: (id: string, how?: Write): Promise<Went> => data(ask('POST', of(id) + '/unpublish', how)),
    /** Publish the draft as it is now at that time. */
    schedule: (id: string, when: Date | string, { seen, ...how }: Write & { seen?: string } = {}): Promise<T> =>
      data(ask('PUT', of(id) + '/schedule', { ...how, body: { at: typeof when === 'string' ? when : when.toISOString(), seen } })),
    unschedule: (id: string, how?: Once): Promise<void> => ask('DELETE', of(id) + '/schedule', how),
    versions: (id: string, query: ListOptions = {}): Promise<Part<Version>> => ask('GET', of(id) + '/versions', { query: { ...query } }),
    /** Make the draft what it was in that version. */
    goBack: (id: string, version: string, how?: Write): Promise<T> => data(ask('POST', of(id) + '/versions' + at(version) + '/restore', how)),
  };
}

function pages(ask: Request) {
  const of = (id: string) => '/pages' + at(id || 'index');
  const list = (query: ListOptions = {}): Promise<Part<DraftLine>> => ask('GET', '/pages', { query: { ...query } });
  return {
    ...drafts<DraftPage>(ask, of),
    list,
    all: (query: ListOptions = {}) => each<DraftLine>((cursor) => list({ limit: 100, ...query, cursor: cursor ?? query.cursor })),
    create: (body: Pick<Page, 'title' | 'slug'>, how?: Once): Promise<DraftPage> => data(ask('POST', '/pages', { ...how, body })),
    change: (id: string, body: PageChange, how?: Write): Promise<DraftPage> => data(ask('PATCH', of(id), { ...how, body })),
    trash: (id: string, how?: Write): Promise<void> => ask('DELETE', of(id), how),
  };
}

function items<C, S extends Slug<C>>(ask: Request, slug: S) {
  const below = at('collections', slug, 'items');
  const of = (id: string) => below + at(id);
  type Asked = ItemOptions<C, S> & { q?: string; state?: 'draft' | 'live' | 'published' | 'changed' | 'scheduled' | 'trashed' };
  const list = ({ filter, ...query }: Asked = {}): Promise<Part<Draft<C, S>>> => ask('GET', below, { query: { ...query, ...filters(filter) } });
  return {
    ...drafts<Draft<C, S>>(ask, of),
    list,
    all: (query: Asked = {}) => each<Draft<C, S>>((cursor) => list({ limit: 100, ...query, cursor: cursor ?? query.cursor })),
    create: (body: ItemChange<C, S> & { seo?: Seo }, how?: Once): Promise<Draft<C, S>> => data(ask('POST', below, { ...how, body })),
    change: (id: string, body: ItemChange<C, S>, how?: Write): Promise<Draft<C, S>> => data(ask('PATCH', of(id), { ...how, body })),
    /** `detach` takes it out of the fields of others that lead to it. */
    trash: (id: string, { detach, ...how }: Write & { detach?: boolean } = {}): Promise<void> => ask('DELETE', of(id), { ...how, query: { detach } }),
  };
}

/** Everything that needs a key. */
export function manage<C>(ask: Request) {
  const collection = (id: string) => at('collections', id);
  const files = (query: ListOptions & { q?: string; kind?: 'image' | 'video' | 'audio' | 'file' } = {}): Promise<Part<LibraryFile>> => ask('GET', '/media', { query: { ...query } });
  const redirects = (query: ListOptions = {}): Promise<Part<Redirect>> => ask('GET', '/redirects', { query: { ...query } });
  const messages = (form: string, query: { cursor?: string } = {}): Promise<{ data: Message[]; page: { nextCursor: string | null } }> =>
    ask('GET', at('forms', form, 'messages'), { query });
  return {
    /** Whose key this is, and what it may do now. */
    whoami: (): Promise<Me> => data(ask('GET', '')),
    pages: pages(ask),
    items: <S extends Slug<C>>(slug: S) => items<C, S>(ask, slug),
    collections: {
      list: (): Promise<Collection[]> => data(ask('GET', '/collections')),
      get: async (id: string): Promise<Collection | undefined> => (await orNothing(ask<Data<Collection>>('GET', collection(id))))?.data,
      create: (body: NewCollection, how?: Once): Promise<Collection> => data(ask('POST', '/collections', { ...how, body })),
      change: (id: string, body: CollectionChange, how?: Once): Promise<Collection> => data(ask('PATCH', collection(id), { ...how, body })),
      /** For good, with its items. */
      delete: (id: string, how?: Once): Promise<void> => ask('DELETE', collection(id), how),
      addField: (id: string, body: NewField, how?: Once): Promise<Field> => data(ask('POST', collection(id) + '/fields', { ...how, body })),
      changeField: (id: string, field: string, body: FieldChange, how?: Once): Promise<Field> => data(ask('PATCH', collection(id) + '/fields' + at(field), { ...how, body })),
      deleteField: (id: string, field: string, how?: Once): Promise<void> => ask('DELETE', collection(id) + '/fields' + at(field), how),
    },
    media: {
      list: files,
      all: (query: Parameters<typeof files>[0] = {}) => each<LibraryFile>((cursor) => files({ limit: 100, ...query, cursor: cursor ?? query.cursor })),
      get: async (id: string): Promise<LibraryFile | undefined> => (await orNothing(ask<Data<LibraryFile>>('GET', at('media', id))))?.data,
      /** The same file again gives the one that is there. */
      upload(file: Blob, name = 'name' in file && typeof file.name === 'string' ? file.name : 'file'): Promise<LibraryFile> {
        const form = new FormData();
        form.set('file', file, name);
        return data(ask('POST', '/media', { form }));
      },
      change: (id: string, body: { alt?: string; name?: string; captions?: object[] }, how?: Once): Promise<LibraryFile> => data(ask('PATCH', at('media', id), { ...how, body })),
      delete: (id: string, how?: Once): Promise<void> => ask('DELETE', at('media', id), how),
    },
    forms: {
      list: (): Promise<Form[]> => data(ask('GET', '/forms')),
      /** Newest first. */
      messages,
      allMessages: (form: string) => each<Message>((cursor) => messages(form, { cursor })),
    },
    menu: {
      get: (): Promise<Menu> => data(ask('GET', '/menu')),
      /** Visitors see it at once. */
      set: (links: MenuLink[], how?: Write): Promise<Menu> => data(ask('PUT', '/menu', { ...how, body: { links } })),
    },
    redirects: {
      list: redirects,
      all: (query: ListOptions = {}) => each<Redirect>((cursor) => redirects({ limit: 100, ...query, cursor: cursor ?? query.cursor })),
      /** `to` is the id or the path of a page or an item. */
      create: (body: { from: string; to: string }, how?: Once): Promise<Redirect> => data(ask('POST', '/redirects', { ...how, body })),
      delete: (id: string, how?: Once): Promise<void> => ask('DELETE', at('redirects', id), how),
    },
    /** What `gesso promote` uses to bring pages, menu and design to another installation. */
    promotions: {
      /** Everything here with the sum of its content, to compare two installations. */
      manifest: (): Promise<Manifest> => data(ask('GET', '/promotion')),
      /** One thing as `send` takes it on the other side. With `live`, as visitors see it. */
      read: (kind: string, id: string, query: { live?: boolean } = {}): Promise<object> => data(ask('GET', at('promotion', kind, id), { query })),
      /** All of it or nothing, as drafts in one release. With `check`, nothing is stored. */
      send: (body: object, how?: Once): Promise<Promoted> => data(ask('POST', '/promotions', { ...how, body })),
      publish: (id: string, body: Partial<Pick<Promoted, 'seen'>>, how?: Once): Promise<object> => data(ask('POST', at('promotions', id) + '/publish', { ...how, body })),
      /** What visitors saw before, and the drafts from before. */
      undo: (id: string, how?: Once): Promise<{ stay: string[] }> => data(ask('POST', at('promotions', id) + '/undo', how)),
    },
    /** Whether the files of the site are up to date. */
    status: (): Promise<{
      state: string;
      version: string;
      lastPublishedAt: number | null;
      lastBackupAt: number | null;
      waitingReviews: number;
      [more: string]: unknown;
    }> => data(ask('GET', '/status')),
  };
}
