import { describe, expect, it, vi } from 'vitest';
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
import type { Upload } from '../api/upload';
import { accepts, formatsOf, kindOfFile, lengthOf, sizeOf } from './formats';

const H = 'a'.repeat(64);
const item: MediaItem = {
  id: H,
  kind: 'image',
  mime: 'image/png',
  bytes: 123,
  name: 'door.png',
  alt: 'A red door',
  width: 2000,
  height: 1000,
  durationMs: null,
  src: `/media/${H}.png`,
  variants: [
    { src: `/media/${H}-480.png`, width: 480, height: 240 },
    { src: `/media/${H}-960.png`, width: 960, height: 480 },
  ],
  captions: [],
  createdAt: 1,
};
const limits = { image: 1, video: 2, audio: 2, document: 3 };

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
    expect(isMediaItem({ ...item, kind: 'program' })).toBe(false);
    expect(isMediaItem({ ...item, captions: undefined })).toBe(false);
    const { alt: _alt, ...noAlt } = item;
    expect(isMediaItem(noAlt)).toBe(false);
  });

  it('only trusts same-origin media URLs, so a bad reply cannot point an <img> elsewhere', () => {
    for (const src of ['https://evil.test/x.png', '//evil.test/x.png', 'javascript:alert(1)', '/media/../x.png', `/media/${H}.png?x`, '/etc/passwd']) {
      expect(isMediaItem({ ...item, src })).toBe(false);
    }
    expect(isMediaItem({ ...item, variants: [{ src: 'https://evil.test/a.png', width: 480, height: 1 }] })).toBe(false);
    const caption = { mediaId: H, src: `/media/${H}.vtt`, language: 'en', label: 'English', default: true };
    const film = { ...item, kind: 'video', src: `/media/${H}.mp4`, durationMs: 1500, variants: [], captions: [caption] };
    expect(isMediaItem(film)).toBe(true);
    expect(isMediaItem({ ...film, captions: [{ ...caption, src: 'https://evil.test/a.vtt' }] })).toBe(false);
  });
});

describe('isMediaPage', () => {
  it('needs items and a string or null cursor', () => {
    expect(isMediaPage({ items: [item], next: null, limits })).toBe(true);
    expect(isMediaPage({ items: [], next: '1.abc', limits })).toBe(true);
    expect(isMediaPage({ items: [], next: null })).toBe(false);
    expect(isMediaPage({ items: [item], limits })).toBe(false);
    expect(isMediaPage({ items: [{ ...item, id: 3 }], next: null, limits })).toBe(false);
    expect(isMediaPage({ items: 'x', next: null, limits })).toBe(false);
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
    const { fn, calls } = fake(200, { items: [item], next: '5.' + H, limits });
    const signal = new AbortController().signal;
    const page = await listMedia({ before: '1.x y', q: 'red & blue', kind: 'image', mime: 'image/svg+xml', signal }, fn);
    expect(page.items).toHaveLength(1);
    expect(page.next).toBe('5.' + H);
    expect(calls[0]?.url).toBe('/api/editor/media?before=1.x+y&q=red+%26+blue&kind=image&mime=image%2Fsvg%2Bxml');
    expect(calls[0]?.init?.signal).toBe(signal);
    expect((await listMedia(undefined, fake(200, { items: [], next: null, limits }).fn)).items).toEqual([]);
  });

  it('rejects a malformed reply and reports server errors', async () => {
    await expect(listMedia(undefined, fake(200, { items: [{ id: 1 }], next: null }).fn)).rejects.toThrow('Unexpected response');
    await expect(listMedia(undefined, fake(401, { error: 'unauthorized', message: 'sign in required' }).fn)).rejects.toThrow('sign in required');
    await expect(listMedia(undefined, fake(500, 'oops').fn)).rejects.toThrow('500');
  });
});

/** An upload that records what is sent and answers once. */
function sent(status: number, body: unknown) {
  const calls: { body: FormData; headers: Record<string, string>; upload: Upload }[] = [];
  const post = (form: FormData, headers: Record<string, string>, upload: Upload) => {
    calls.push({ body: form, headers, upload });
    return Promise.resolve(new Response(JSON.stringify(body), { status }));
  };
  return { post, calls };
}

describe('uploadMedia', () => {
  const png = () => new File([new Uint8Array([1, 2, 3])], 'door.png', { type: 'image/png' });

  it('sends the file, its words and the CSRF header', async () => {
    const { post, calls } = sent(201, item);
    const upload = { onProgress: () => {} };
    expect(await uploadMedia(png(), 'A red door', upload, 'gesso_csrf=tok', post)).toEqual(item);
    expect(calls[0]?.headers).toEqual({ 'x-csrf-token': 'tok' }); // the browser adds the multipart boundary
    expect(calls[0]?.body.get('alt')).toBe('A red door');
    expect(calls[0]?.body.get('file')).toBeInstanceOf(File);
    expect(calls[0]?.upload).toBe(upload);
  });

  it('omits empty alt text', async () => {
    const { post, calls } = sent(201, item);
    await uploadMedia(png(), '', {}, 'gesso_csrf=t', post);
    expect(calls[0]?.body.has('alt')).toBe(false);
  });

  it('says how far it is, and stops when asked', async () => {
    const real = globalThis.XMLHttpRequest;
    const made: FakeRequest[] = [];
    class FakeRequest {
      upload: { onprogress?: (event: object) => void } = {};
      headers: Record<string, string> = {};
      status = 0;
      responseText = '';
      onload?: () => void;
      onerror?: () => void;
      onabort?: () => void;
      constructor() {
        made.push(this);
      }
      open() {}
      send() {}
      setRequestHeader(name: string, value: string) {
        this.headers[name] = value;
      }
      abort() {
        this.onabort?.();
      }
    }
    vi.stubGlobal('XMLHttpRequest', FakeRequest);
    try {
      const parts: number[] = [];
      const done = uploadMedia(png(), '', { onProgress: (part) => parts.push(part) }, 'gesso_csrf=t');
      made[0]?.upload.onprogress?.({ lengthComputable: true, loaded: 1, total: 4 });
      expect(parts).toEqual([0.25]);
      Object.assign(made[0]!, { status: 201, responseText: JSON.stringify(item) });
      made[0]?.onload?.();
      expect(await done).toEqual(item);

      const stop = new AbortController();
      const stopped = uploadMedia(png(), '', { signal: stop.signal }, 'gesso_csrf=t');
      stop.abort();
      await expect(stopped).rejects.toMatchObject({ name: 'AbortError' });

      const lost = uploadMedia(png(), '', {}, 'gesso_csrf=t');
      made[2]?.onerror?.();
      await expect(lost).rejects.toThrow('connection was lost');
    } finally {
      vi.stubGlobal('XMLHttpRequest', real);
    }
  });

  it('turns server refusals into readable errors', async () => {
    const msg = (status: number, body: unknown) =>
      uploadMedia(png(), '', {}, 'gesso_csrf=t', sent(status, body).post).then(
        () => 'ok',
        (e: unknown) => (e instanceof Error ? e.message : ''),
      );
    expect(await msg(422, { error: 'validation', message: 'the image is corrupt' })).toBe('the image is corrupt');
    expect(await msg(413, 'not json')).toBe('That file is too large.');
    expect(await msg(415, null)).toMatch(/files of this type/);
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

describe('what a file is', () => {
  it('goes by the type, and by the name where the system knows no type', () => {
    expect(kindOfFile({ name: 'a.bin', type: 'application/pdf' })).toBe('document');
    expect(kindOfFile({ name: 'Notes.VTT', type: '' })).toBe('document');
    expect(kindOfFile({ name: 'photo.JPEG', type: '' })).toBe('image');
    expect(kindOfFile({ name: 'song.mp3', type: 'audio/mp3' })).toBe('audio');
    expect(kindOfFile({ name: 'page.html', type: 'text/html' })).toBeNull();
    expect(kindOfFile({ name: 'noname', type: '' })).toBeNull();
  });

  it('offers the formats of one kind', () => {
    expect(formatsOf('video').map(([, name]) => name)).toEqual(['MP4', 'WebM']);
    expect(accepts('image')).toContain('image/jpeg,.jpg,.jpeg');
    expect(accepts('image')).not.toContain('pdf');
    expect(accepts()).toContain('.vtt');
  });

  it('writes sizes and lengths as people read them', () => {
    expect([200, 4096, 1_572_864, 209_715_200].map((n) => sizeOf(n).replace('\u00a0', ' '))).toEqual(['200 B', '4 KB', '1.5 MB', '200 MB']);
    expect([400, 65_000, 3_723_000].map(lengthOf)).toEqual(['0:01', '1:05', '1:02:03']);
  });
});
