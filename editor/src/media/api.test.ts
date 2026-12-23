import { describe, expect, it } from 'vitest';
import {
  csrfFromCookie,
  deleteMedia,
  isMediaItem,
  isMediaPage,
  listMedia,
  MediaInUseError,
  thumbnail,
  toPicked,
  uploadMedia,
  type MediaItem,
} from './api';

const H = 'a'.repeat(64);
const item: MediaItem = {
  id: H,
  mime: 'image/png',
  bytes: 123,
  name: 'door.png',
  alt: 'A red door',
  width: 2000,
  height: 1000,
  src: `/media/${H}.png`,
  variants: [
    { src: `/media/${H}-480.png`, width: 480, height: 240 },
    { src: `/media/${H}-960.png`, width: 960, height: 480 },
  ],
  createdAt: 1,
};

/** A fetch stand-in that records its calls and answers once. */
function fake(status: number, body: unknown) {
  const calls: { url: string; init?: RequestInit }[] = [];
  const fn: typeof fetch = (url, init) => {
    calls.push({ url: String(url), init });
    return Promise.resolve(new Response(JSON.stringify(body), { status }));
  };
  return { fn, calls };
}

describe('isMediaItem', () => {
  it('accepts what the server sends', () => {
    expect(isMediaItem(item)).toBe(true);
    expect(isMediaItem({ ...item, variants: [] })).toBe(true);
  });

  it('rejects bad shapes', () => {
    expect(isMediaItem(null)).toBe(false);
    expect(isMediaItem([])).toBe(false);
    expect(isMediaItem({ ...item, id: 1 })).toBe(false);
    expect(isMediaItem({ ...item, width: '2000' })).toBe(false);
    expect(isMediaItem({ ...item, width: Infinity })).toBe(false);
    expect(isMediaItem({ ...item, variants: [{ src: `/media/${H}-480.png`, width: 480 }] })).toBe(false);
    expect(isMediaItem({ ...item, variants: 'none' })).toBe(false);
    const { alt: _alt, ...noAlt } = item;
    expect(isMediaItem(noAlt)).toBe(false);
  });

  it('only trusts same-origin media URLs, so a bad reply cannot point an <img> elsewhere', () => {
    for (const src of ['https://evil.test/x.png', '//evil.test/x.png', 'javascript:alert(1)', '/media/../x.png', `/media/${H}.png?x`, '/etc/passwd']) {
      expect(isMediaItem({ ...item, src })).toBe(false);
    }
    expect(isMediaItem({ ...item, variants: [{ src: 'https://evil.test/a.png', width: 480, height: 1 }] })).toBe(false);
  });
});

describe('isMediaPage', () => {
  it('needs items and a string or null cursor', () => {
    expect(isMediaPage({ items: [item], next: null })).toBe(true);
    expect(isMediaPage({ items: [], next: '1.abc' })).toBe(true);
    expect(isMediaPage({ items: [item] })).toBe(false);
    expect(isMediaPage({ items: [{ ...item, id: 3 }], next: null })).toBe(false);
    expect(isMediaPage({ items: 'x', next: null })).toBe(false);
    expect(isMediaPage(null)).toBe(false);
  });
});

describe('thumbnail and toPicked', () => {
  it('uses the 480 variant, falling back to the original', () => {
    expect(thumbnail(item)).toBe(`/media/${H}-480.png`);
    expect(thumbnail({ ...item, variants: [] })).toBe(item.src);
    expect(thumbnail({ ...item, variants: [item.variants[1]!] })).toBe(item.src);
  });

  it('hands back the renderer image shape', () => {
    expect(toPicked(item)).toEqual({
      src: item.src,
      alt: 'A red door',
      width: 2000,
      height: 1000,
      variants: [
        { src: `/media/${H}-480.png`, width: 480 },
        { src: `/media/${H}-960.png`, width: 960 },
      ],
    });
  });
});

describe('csrfFromCookie', () => {
  it('reads the double-submit token', () => {
    expect(csrfFromCookie('a=1; gesso_csrf=abc123; b=2')).toBe('abc123');
    expect(csrfFromCookie('gesso_csrf=zz')).toBe('zz');
    expect(csrfFromCookie('x_gesso_csrf=nope')).toBe('');
    expect(csrfFromCookie('')).toBe('');
  });
});

describe('listMedia', () => {
  it('requests a page and validates it', async () => {
    const { fn, calls } = fake(200, { items: [item], next: '5.' + H });
    const signal = new AbortController().signal;
    const page = await listMedia({ before: '1.x y', q: 'red & blue', mime: 'image/svg+xml', signal }, fn);
    expect(page.items).toHaveLength(1);
    expect(page.next).toBe('5.' + H);
    expect(calls[0]?.url).toBe('/api/editor/media?before=1.x+y&q=red+%26+blue&mime=image%2Fsvg%2Bxml');
    expect(calls[0]?.init?.signal).toBe(signal);
    expect((await listMedia(undefined, fake(200, { items: [], next: null }).fn)).items).toEqual([]);
  });

  it('rejects a malformed reply and reports server errors', async () => {
    await expect(listMedia(undefined, fake(200, { items: [{ id: 1 }], next: null }).fn)).rejects.toThrow('Unexpected response');
    await expect(listMedia(undefined, fake(401, { error: 'unauthorized', message: 'sign in required' }).fn)).rejects.toThrow('sign in required');
    await expect(listMedia(undefined, fake(500, 'oops').fn)).rejects.toThrow('500');
  });
});

describe('uploadMedia', () => {
  const png = () => new File([new Uint8Array([1, 2, 3])], 'door.png', { type: 'image/png' });

  it('posts multipart with the CSRF header and no hand-set content type', async () => {
    const { fn, calls } = fake(201, item);
    const got = await uploadMedia(png(), 'A red door', 'gesso_csrf=tok', fn);
    expect(got).toEqual(item);
    const init = calls[0]?.init;
    expect(calls[0]?.url).toBe('/api/editor/media');
    expect(init?.method).toBe('POST');
    expect(init?.headers).toEqual({ 'x-csrf-token': 'tok' }); // the browser adds the multipart boundary
    expect(init?.body).toBeInstanceOf(FormData);
    const form = init?.body;
    if (!(form instanceof FormData)) throw new Error('expected FormData');
    expect(form.get('alt')).toBe('A red door');
    expect(form.get('file')).toBeInstanceOf(File);
  });

  it('omits empty alt text', async () => {
    const { fn, calls } = fake(201, item);
    await uploadMedia(png(), '', 'gesso_csrf=t', fn);
    const form = calls[0]?.init?.body;
    expect(form instanceof FormData && form.has('alt')).toBe(false);
  });

  it('turns server refusals into readable errors', async () => {
    const msg = (status: number, body: unknown) =>
      uploadMedia(png(), '', 'gesso_csrf=t', fake(status, body).fn).then(
        () => 'ok',
        (e: unknown) => (e instanceof Error ? e.message : ''),
      );
    expect(await msg(422, { error: 'validation', message: 'the image is corrupt' })).toBe('the image is corrupt');
    expect(await msg(413, 'not json')).toBe('That file is too large.');
    expect(await msg(415, null)).toMatch(/JPEG, PNG/);
    expect(await msg(403, null)).toMatch(/permission/);
    expect(await msg(502, null)).toBe('The server answered 502.');
    expect(await msg(201, { id: 'x' })).toBe('Unexpected response from the server.');
  });
});

describe('deleteMedia', () => {
  it('sends csrf and treats 204 as success', async () => {
    const calls: { url: string; init?: RequestInit }[] = [];
    const fn: typeof fetch = (url, init) => {
      calls.push({ url: String(url), init });
      return Promise.resolve(new Response(null, { status: 204 }));
    };
    await deleteMedia(H, 'gesso_csrf=tok', fn);
    expect(calls[0]?.url).toBe(`/api/editor/media/${H}`);
    expect(calls[0]?.init).toEqual({ method: 'DELETE', headers: { 'x-csrf-token': 'tok' } });
  });

  it('does not offer to delete anyway when another account is signed in', async () => {
    const refused = deleteMedia(H, 'gesso_csrf=t', fake(409, { error: 'other_account', message: 'Sign in as yourself again.' }).fn);
    await expect(refused).rejects.not.toBeInstanceOf(MediaInUseError);
    await expect(refused).rejects.toThrow(/^Sign in as yourself again\.$/);
  });

  it('surfaces in-use pages and force-deletes', async () => {
    const used = { id: 'page', title: 'About', slug: 'about' };
    const message = 'This file is still used in the site header and the page "About".';
    const first = fake(409, { error: 'in_use', message, pages: [used] });
    const refused = deleteMedia(H, 'gesso_csrf=t', first.fn);
    await expect(refused).rejects.toBeInstanceOf(MediaInUseError);
    await expect(refused).rejects.toThrow(message + ' Delete it anyway?');
    const calls: { url: string }[] = [];
    const fn: typeof fetch = (url) => {
      calls.push({ url: String(url) });
      return Promise.resolve(new Response(null, { status: 204 }));
    };
    await deleteMedia(H, 'gesso_csrf=t', fn, true);
    expect(calls[0]?.url).toBe(`/api/editor/media/${H}?force=1`);
  });
});
