import { isMoved } from '../publish/checks';
import { describe, expect, it, vi } from 'vitest';
import { isNode } from '../state';
import type { Node, Page } from '../state/types';
import { postCreate, postPublish } from './api';
import { createAndSwitch, publishAfterFlush, runPatchPage, runPublish, runTrashPage, slugError, titleError } from './flow';
import { slugify } from '../slug';
import { NEW } from '../state/standing';

const LIVE = { ...NEW, public: true };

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

const created: Page = { id: 'page', name: 'About', siteId: 'site', root, standing: NEW };

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
}

describe('publish button', () => {
  it('flushes persist before publishing and records what visitors see now', async () => {
    const order: string[] = [];
    let at: unknown;
    const post = vi.fn(async () => {
      order.push('post');
      return json({ id: 'p', publishedAt: 42, standing: LIVE });
    });
    await runPublish({
      allowed: true,
      action: 'publish',
      page: { id: 'p' },
      flush: async () => {
        order.push('flush');
      },
      sticky: () => null,
      cookie: 'gesso_csrf=tok',
      post,
      setStanding: (_id, next) => {
        order.push('set');
        at = next;
      },
    });
    expect(order).toEqual(['flush', 'post', 'set']);
    expect(at).toEqual(LIVE);
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p/publish', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': 'tok' },
      body: '{}',
    });
  });

  it('sends the drafts that go out in the same step, and the place in the menu', async () => {
    const post = vi.fn(async () => json({ id: 'p', publishedAt: 42, standing: LIVE }));
    const also = [{ id: 'blog', seen: '4.0.0.0' }, { id: 'ada', seen: '1.0.0.0' }];
    await runPublish({
      allowed: true, action: 'publish', page: { id: 'p' }, flush: async () => {}, sticky: () => null, cookie: '', post, what: { seen: '3.0.0.0', also, menu: true },
      setStanding: () => {},
    });
    expect(JSON.parse((post.mock.calls as unknown as [string, RequestInit][])[0][1].body as string)).toEqual({ seen: '3.0.0.0', with: also, menu: true });
  });

  it('says that a draft moved, with everything the server knows about it', async () => {
    const post = vi.fn(async () => json({ error: 'moved', message: 'Ana changed “About”.', id: 'p', title: 'About', by: 'Ana' }, 409));
    const refused = await runPublish({
      allowed: true, action: 'publish', page: { id: 'p' }, flush: async () => {}, sticky: () => null, cookie: '', post, what: { seen: '3.0.0.0' },
      setStanding: () => {},
    }).catch((cause: unknown) => cause);
    expect(isMoved(refused)).toBe(true);
    expect(refused).toMatchObject({ message: 'Ana changed “About”.', body: { id: 'p', by: 'Ana' } });
    expect(post).toHaveBeenCalledTimes(1);
  });

  it('does not publish when flushPersist rejects', async () => {
    const post = vi.fn();
    await expect(
      publishAfterFlush(
        () => Promise.reject(new Error('save failed')),
        () => null,
        () => postPublish('p', 'gesso_csrf=tok', post, {}),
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
        setStanding: () => {},
      }),
    ).rejects.toThrow(/permission/);
    expect(post).not.toHaveBeenCalled();
  });

  it('unpublishes a live page after the flush', async () => {
    const setStanding = vi.fn();
    const post = vi.fn(async () => json({ id: 'p', standing: NEW }));
    await runPublish({
      allowed: true,
      action: 'unpublish',
      page: { id: 'p' },
      flush: async () => {},
      sticky: () => null,
      cookie: 'gesso_csrf=tok',
      post,
      setStanding,
    });
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p/unpublish', expect.anything());
    expect(setStanding).toHaveBeenCalledWith('p', NEW);
  });

  it('republishes a live page without unpublishing first', async () => {
    const setStanding = vi.fn();
    const post = vi.fn(async () => json({ id: 'p', publishedAt: 42, standing: LIVE }));
    await runPublish({
      allowed: true,
      action: 'publish',
      page: { id: 'p' },
      flush: async () => {},
      sticky: () => null,
      cookie: 'gesso_csrf=tok',
      post,
      setStanding,
    });
    expect(post).toHaveBeenCalledWith('/api/editor/pages/p/publish', expect.anything());
    expect(setStanding).toHaveBeenCalledWith('p', LIVE);
  });

  it('does not republish when a sticky save error is active', async () => {
    const post = vi.fn();
    await expect(
      runPublish({
        allowed: true,
        action: 'publish',
        page: { id: 'p' },
        flush: async () => {},
        sticky: () => sticky,
        cookie: 'gesso_csrf=tok',
        post,
        setStanding: () => {},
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
    expect(slugError('a'.repeat(65))).toBe('This address is too long.');
    expect(slugError('docs/nul')).toBe('Gesso needs this address itself. Choose another one.');
    expect(slugError('media')).toBe('Gesso needs this address itself. Choose another one.');
    expect(slugError('index')).toBe('Gesso needs this address itself. Choose another one.');
    expect(slugError('con')).toBe('Gesso needs this address itself. Choose another one.');
    expect(slugError('nul')).toBe('Gesso needs this address itself. Choose another one.');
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
