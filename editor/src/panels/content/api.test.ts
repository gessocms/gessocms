import { describe, expect, it } from 'vitest';
import { appendById, isCollection, type Collection } from './api';
import { createMockContent } from './mock';

const collection: Collection = { id: 'col_posts', site_id: 'site_acme', name: 'Posts', slug: 'posts' };

describe('content guards', () => {
  it('accepts a collection as the server describes it', () => {
    expect(isCollection({ ...collection, items: 3, fields: [{ type: 'repeater' }] })).toBe(true);
    expect(isCollection({ ...collection, slug: undefined })).toBe(false);
  });

  it('merges later pages by id so Load more does not duplicate rows', () => {
    const a = { id: '1', slug: 'a' };
    const b = { id: '2', slug: 'b' };
    const c = { id: '3', slug: 'c' };
    expect(appendById([a, b], [b, c])).toEqual([a, b, c]);
    expect(appendById([a], [a])).toEqual([a]);
  });
});

describe('mock content api', () => {
  it('renames pages, and trash restores or purges', async () => {
    const api = createMockContent({
      sites: [{ id: 'site_acme', name: 'Acme', domain: 'acme.test', created_at: 1 }],
      pages: [
        { id: 'page_home', site_id: 'site_acme', slug: '', title: 'Home', updated_at: 1 },
        { id: 'page_about', site_id: 'site_acme', slug: 'about', title: 'About', updated_at: 2 },
      ],
      collections: [collection],
    });
    const page = await api.patchPage('page_about', { title: 'Team', slug: 'team' });
    expect(page).toMatchObject({ title: 'Team', slug: 'team' });
    await api.trashPage('page_about');
    expect((await api.listPages('site_acme')).pages.map((p) => p.id)).toEqual(['page_home']);
    expect((await api.listTrashed('site_acme')).pages.map((p) => p.id)).toEqual(['page_about']);
    await api.restorePage('page_about');
    expect((await api.listPages('site_acme')).pages.some((p) => p.id === 'page_about')).toBe(true);
    await api.trashPage('page_about');
    await api.purgePage('page_about');
    expect((await api.listTrashed('site_acme')).pages).toEqual([]);
  });
});
