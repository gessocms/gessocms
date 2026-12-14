import type { Collection, Item, PageRow, Site } from './api';

export const fixtureSites: Site[] = [
  { id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 },
];

export const fixturePages: PageRow[] = [
  { id: 'page_home', site_id: 'site_acme', slug: '', title: 'Home', updated_at: 1 },
  { id: 'page_about', site_id: 'site_acme', slug: 'about', title: 'About us', updated_at: 2 },
];

export const fixtureCollections: Collection[] = [
  {
    id: 'col_posts',
    site_id: 'site_acme',
    name: 'Posts',
    slug: 'posts',
    fields: [
      { id: 'fld_title', name: 'Title', key: 'title', type: 'text', required: true, position: 0 },
      { id: 'fld_date', name: 'Published on', key: 'published_on', type: 'date', required: false, position: 1 },
    ],
  },
];

export const fixtureItems: Item[] = [];
