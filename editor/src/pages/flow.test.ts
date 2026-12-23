import { describe, expect, it, vi } from 'vitest';
import { isNode } from '../state';
import type { Node, Page } from '../state/types';
import { postCreate, postPublish } from './api';
import { createAndSwitch, publishAfterFlush, runPatchPage, runPublish, runTrashPage, showPublishButton, slugError, titleError } from './flow';
import { slugify } from '../slug';

const sticky = 'The server refused this edit.';

const root: Node = {
  id: 'page',
  kind: 'page',
  props: {},
  children: [
    {
      id: 'section',
      kind: 'section',
      props: {},
      children: [{ id: 'heading', kind: 'heading', props: { text: 'About', level: 1 }, children: [] }],
    },
  ],
};

const created: Page = { id: 'page', name: 'About', siteId: 'site', root, publishedAt: null };

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
}

describe('publish button', () => {
  it('hides republish when a live page has no unpublished edits', () => {
    expect(showPublishButton({ publishedAt: null })).toBe(true);
    expect(showPublishButton({ publishedAt: 1, hasUnpublishedEdits: false })).toBe(false);
    expect(showPublishButton({ publishedAt: 1, hasUnpublishedEdits: true })).toBe(true);
    expect(showPublishButton(null)).toBe(false);
  });

  it('flushes persist before publishing and records the published time', async () => {
    const order: string[] = [];
    let at: number | null = null;
    const post = vi.fn(async () => {
      order.push('post');
      return json({ id: 'p', publishedAt: 42 });
    });
    await runPublish({
      allowed: true,
      action: 'publish',
      page: { id: 'p', publishedAt: null },
      flush: async () => {
        order.push('flush');
      },
      sticky: () => null,
      cookie: 'gesso_csrf=tok',
      post,
      setPublished: (_id, next) => {
        order.push('set');
        at = next;
      },
    });
    expect(order).toEqual(['flush', 'post', 'set']);
    expect(at).toBe(42);
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p/publish', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
    });
  });

  it('sends the drafts that go out in the same step', async () => {
    const post = vi.fn(async () => json({ id: 'p', publishedAt: 42 }));
    const also = ['blog', 'ada'];
    await runPublish({
      allowed: true, action: 'publish', page: { id: 'p' }, flush: async () => {}, sticky: () => null, cookie: '', post, also,
      setPublished: () => {}, revision: () => 3,
    });
    expect(JSON.parse((post.mock.calls as unknown as [string, RequestInit][])[0][1].body as string)).toEqual({ revision: 3, with: also });
  });

  const stale = (you: boolean) =>
    json(
      { error: 'conflict', message: 'Ana changed this page.', by: { name: 'Ana', you }, revision: 9, page: { id: 'p' } },
      409,
    );
  const publishAt = (post: typeof fetch, same: boolean) => {
    let revision = 7;
    return runPublish({
      allowed: true,
      action: 'publish',
      page: { id: 'p' },
      flush: async () => {},
      sticky: () => null,
      cookie: '',
      post,
      setPublished: () => {},
      revision: () => revision,
      pull: async () => {
        revision = 9;
        return same;
      },
    });
  };
  const bodies = (post: { mock: { calls: unknown[][] } }) =>
    post.mock.calls.map((call) => JSON.parse(String((call[1] as RequestInit).body)));

  it('publishes the revision on screen, or shows what someone else changed instead', async () => {
    const post = vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => stale(false));
    await expect(publishAt(post, false)).rejects.toThrow(/^Ana changed this page\. .*Check it, then publish again\.$/);
    expect(bodies(post)).toEqual([{ revision: 7 }]);
    // Someone else's change needs a look even when it does not show on the canvas.
    const again = vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => stale(false));
    await expect(publishAt(again, true)).rejects.toThrow(/publish again/);
    expect(again).toHaveBeenCalledTimes(1);
  });

  it('does not ask twice when only this user changed something off the canvas', async () => {
    const post = vi
      .fn(async (_url: RequestInfo | URL, _init?: RequestInit) => json({ id: 'p', publishedAt: 3 }))
      .mockImplementationOnce(async () => stale(true));
    await publishAt(post, true);
    expect(bodies(post)).toEqual([{ revision: 7 }, { revision: 9 }]);
  });

  it('does not publish when flushPersist rejects', async () => {
    const post = vi.fn();
    await expect(
      publishAfterFlush(
        () => Promise.reject(new Error('save failed')),
        () => null,
        () => postPublish('p', 'gesso_csrf=tok', post),
      ),
    ).rejects.toThrow('save failed');
    expect(post).not.toHaveBeenCalled();
  });

  it('leaves viewers unable to publish', async () => {
    const post = vi.fn();
    await expect(
      runPublish({
        allowed: false,
        action: 'publish',
        page: { id: 'p' },
        flush: async () => {},
        sticky: () => null,
        cookie: '',
        post,
        setPublished: () => {},
      }),
    ).rejects.toThrow(/permission/);
    expect(post).not.toHaveBeenCalled();
  });

  it('unpublishes a live page after the flush', async () => {
    const setPublished = vi.fn();
    const post = vi.fn(async () => json({ id: 'p', publishedAt: null }));
    await runPublish({
      allowed: true,
      action: 'unpublish',
      page: { id: 'p', publishedAt: 9 },
      flush: async () => {},
      sticky: () => null,
      cookie: 'gesso_csrf=tok',
      post,
      setPublished,
    });
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p/unpublish', expect.anything());
    expect(setPublished).toHaveBeenCalledWith('p', null);
  });

  it('republishes a live page without unpublishing first', async () => {
    const setPublished = vi.fn();
    const post = vi.fn(async () => json({ id: 'p', publishedAt: 11 }));
    await runPublish({
      allowed: true,
      action: 'publish',
      page: { id: 'p', publishedAt: 9 },
      flush: async () => {},
      sticky: () => null,
      cookie: 'gesso_csrf=tok',
      post,
      setPublished,
    });
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p/publish', expect.anything());
    expect(setPublished).toHaveBeenCalledWith('p', 11);
  });

  it('does not republish when a sticky save error is active', async () => {
    const post = vi.fn();
    await expect(
      runPublish({
        allowed: true,
        action: 'publish',
        page: { id: 'p', publishedAt: 9 },
        flush: async () => {},
        sticky: () => sticky,
        cookie: 'gesso_csrf=tok',
        post,
        setPublished: () => {},
      }),
    ).rejects.toThrow(sticky);
    expect(post).not.toHaveBeenCalled();
  });
});

describe('new page', () => {
  it('flushes, creates, and switches to the new page', async () => {
    const order: string[] = [];
    const load = vi.fn((page: Page) => {
      order.push('load');
      expect(page.name).toBe('About');
      expect(page.siteId).toBe('site');
    });
    const post = vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => {
      order.push('post');
      return json(created, 201);
    });
    await createAndSwitch(
      { title: ' About ', slug: 'about', siteId: 'site' },
      {
        hasPage: true,
        flush: async () => {
          order.push('flush');
        },
        sticky: () => null,
        cookie: 'gesso_csrf=tok',
        post,
        nodeOk: isNode,
        load,
      },
    );
    expect(order).toEqual(['flush', 'post', 'load']);
    expect(JSON.parse(String(post.mock.calls[0]?.[1]?.body))).toEqual({
      title: 'About',
      slug: 'about',
      site_id: 'site',
    });
  });

  it('does not create a page when a sticky save error is active', async () => {
    const post = vi.fn();
    const load = vi.fn();
    await expect(
      createAndSwitch(
        { title: 'About', slug: 'about' },
        {
          hasPage: true,
          flush: async () => {},
          sticky: () => sticky,
          cookie: '',
          post,
          nodeOk: isNode,
          load,
        },
      ),
    ).rejects.toThrow(sticky);
    expect(post).not.toHaveBeenCalled();
    expect(load).not.toHaveBeenCalled();
  });

  it('creates the first page without flushing when nothing is open', async () => {
    const flush = vi.fn(async () => {});
    const load = vi.fn();
    await createAndSwitch(
      { title: 'Home', slug: '' },
      {
        hasPage: false,
        flush,
        sticky: () => sticky,
        cookie: 'gesso_csrf=tok',
        post: async () => json({ ...created, name: 'Home' }, 201),
        nodeOk: isNode,
        load,
      },
    );
    expect(flush).not.toHaveBeenCalled();
    expect(load).toHaveBeenCalled();
  });

  it('rejects a traversal slug before posting', async () => {
    const post = vi.fn();
    await expect(
      createAndSwitch(
        { title: 'About', slug: '../x' },
        {
          hasPage: false,
          flush: async () => {},
          sticky: () => null,
          cookie: '',
          post,
          nodeOk: isNode,
          load: () => {},
        },
      ),
    ).rejects.toThrow(/lowercase/);
    expect(post).not.toHaveBeenCalled();
  });

  it('suggests a slug and checks title length in UTF-8 bytes', () => {
    expect(slugify('About Us!')).toBe('about-us');
    expect(slugify('Über Crème brûlée')).toBe('uber-creme-brulee');
    // The server spells these.
    for (const title of ['Größe', 'Наша команда', '会社概要']) expect(slugify(title)).toBe('');
    expect(slugify('   ')).toBe('');
    expect(slugError('about')).toBeNull();
    expect(slugError('')).toBeNull();
    expect(slugError('../x')).toBeTruthy();
    expect(slugError('docs/setup/first-steps')).toBeNull();
    for (const path of ['docs/', '/docs', 'docs//setup', 'docs/Setup']) expect(slugError(path)).toMatch(/lowercase/);
    expect(slugError('a/b/c/d/e/f')).toBeNull();
    expect(slugError('a/b/c/d/e/f/g')).toBe('Use at most six levels.');
    expect(slugError('a'.repeat(65))).toBe('Slug is too long.');
    expect(slugError('docs/nul')).toBe('That slug is reserved.');
    expect(slugError('media')).toBe('That slug is reserved.');
    expect(slugError('index')).toBe('That slug is reserved.');
    expect(slugError('con')).toBe('That slug is reserved.');
    expect(slugError('nul')).toBe('That slug is reserved.');
    expect(titleError('  ')).toBe('Title is required.');
    expect(titleError('Hello\nWorld')).toBe('Title has characters that are not allowed.');
    expect(titleError('a\0b')).toBe('Title has characters that are not allowed.');
    expect(titleError('go\u202eod')).toBe('Title has characters that are not allowed.');
    expect(titleError('Hello')).toBeNull();
    expect(titleError('é'.repeat(61))).toBe('Title is too long.');
    expect(titleError('a'.repeat(120))).toBeNull();
  });

  it('names the field that it refuses', async () => {
    const deps = { allowed: true, cookie: '', post: fetch };
    await expect(runPatchPage('p', { title: ' ' }, deps)).rejects.toMatchObject({ field: 'title' });
    await expect(runPatchPage('p', { slug: 'Media Kit' }, deps)).rejects.toMatchObject({ field: 'slug' });
  });
});

describe('page api', () => {
  it('sends the chosen starter with a root slug and no existing site', async () => {
    const post = vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => json(created, 201));
    await postCreate('North Studio', '', undefined, 'gesso_csrf=tok', post, isNode, 'journal');
    expect(JSON.parse(String(post.mock.calls[0]?.[1]?.body))).toEqual({
      title: 'North Studio', slug: '', starter: 'journal',
    });
  });

  it('sends the csrf header and reads a created page', async () => {
    const post = vi.fn(async (_url: RequestInfo | URL, _init?: RequestInit) => json(created, 201));
    const page = await postCreate('About', 'about', undefined, 'gesso_csrf=tok', post, isNode);
    expect(page.id).toBe('page');
    expect(post.mock.calls[0]?.[1]?.headers).toMatchObject({ 'x-csrf-token': 'tok' });
  });
});

describe('page lifecycle', () => {
  it('patches title and slug with csrf and rejects a viewer', async () => {
    const post = vi.fn(async () => json({ id: 'p', name: 'Team', slug: 'team' }));
    const got = await runPatchPage('p', { title: ' Team ', slug: 'team' }, { allowed: true, cookie: 'gesso_csrf=tok', post });
    expect(got).toEqual({ id: 'p', name: 'Team', slug: 'team' });
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p', {
      method: 'PATCH',
      headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
      body: JSON.stringify({ title: 'Team', slug: 'team' }),
    });
    await expect(
      runPatchPage('p', { title: 'X' }, { allowed: false, cookie: 'gesso_csrf=tok', post }),
    ).rejects.toThrow(/permission/);
  });

  it('trashes a page', async () => {
    const post = vi.fn(async () => new Response(null, { status: 204 }));
    await runTrashPage('p', { allowed: true, cookie: 'gesso_csrf=tok', post });
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p', {
      method: 'DELETE',
      headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
    });
  });
});
