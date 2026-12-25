import { describe, expect, it } from 'vitest';
import worker from '../../crates/gesso-server/src/deploy/worker.js';

const FILM = 'site/media/tour.mp4';
const WHOLE = '0123456789';

/** An R2 bucket with one film, by the rules in Cloudflare's documentation. */
function bucket() {
  const object = (body, range) => ({
    size: WHOLE.length, httpEtag: '"abc"', body, range,
    writeHttpMetadata: headers => {
      headers.set('content-type', 'video/mp4');
      headers.set('cache-control', 'public, max-age=31536000, immutable');
    },
  });
  return {
    head: async key => key === FILM ? object(undefined) : null,
    get: async (key, { onlyIf, range }) => {
      if (key !== FILM) return null;
      if (onlyIf.get('if-none-match') === '"abc"') return object(undefined);
      const asked = range?.get('range')?.match(/^bytes=(\d*)-(\d*)$/);
      if (!asked) return object(WHOLE, range && { offset: 0, length: WHOLE.length });
      const [, from, to] = asked;
      if (from === '') return object(WHOLE.slice(-Number(to)), { suffix: Number(to) });
      if (Number(from) >= WHOLE.length) throw new Error('The requested range is not satisfiable');
      const last = to === '' ? WHOLE.length - 1 : Math.min(Number(to), WHOLE.length - 1);
      return object(WHOLE.slice(Number(from), last + 1), { offset: Number(from), length: last + 1 - Number(from) });
    },
  };
}

const ask = (path, headers = {}, method = 'GET') => worker.fetch(
  new Request(`https://studio.example${path}`, { method, headers }),
  { FILES: bucket(), ASSETS: { fetch: async () => new Response('not here', { status: 404 }) } },
);

describe('the worker for large files', () => {
  it('sends a whole film with its type, for good, and says that parts can be asked for', async () => {
    const film = await ask('/media/tour.mp4');
    expect(film.status).toBe(200);
    expect(await film.text()).toBe(WHOLE);
    expect(film.headers.get('content-type')).toBe('video/mp4');
    expect(film.headers.get('accept-ranges')).toBe('bytes');
    expect(film.headers.get('cache-control')).toContain('immutable');
    expect(film.headers.get('x-content-type-options')).toBe('nosniff');
  });

  it.each([
    ['bytes=0-3', '0123', 'bytes 0-3/10'],
    ['bytes=7-', '789', 'bytes 7-9/10'],
    ['bytes=-2', '89', 'bytes 8-9/10'],
    ['bytes=5-99', '56789', 'bytes 5-9/10'],
  ])('sends the part %s, which Safari needs to play at all', async (range, body, said) => {
    const part = await ask('/media/tour.mp4', { range });
    expect(part.status).toBe(206);
    expect(part.headers.get('content-range')).toBe(said);
    expect(part.headers.get('content-length')).toBe(String(body.length));
    expect(await part.text()).toBe(body);
  });

  it('answers what is not in the file, what the browser has, and what only asks about it', async () => {
    const behind = await ask('/media/tour.mp4', { range: 'bytes=50-' });
    expect([behind.status, behind.headers.get('content-range')]).toEqual([416, 'bytes */10']);
    expect((await ask('/media/tour.mp4', { 'if-none-match': '"abc"' })).status).toBe(304);
    const head = await ask('/media/tour.mp4', {}, 'HEAD');
    expect([head.status, head.headers.get('content-length')]).toEqual([200, '10']);
  });

  it('leaves everything else to the files of the site', async () => {
    expect((await ask('/media/gone.mp4')).status).toBe(404);
    expect((await ask('/nothing/')).status).toBe(404);
    expect((await ask('/media/tour.mp4', {}, 'POST')).status).toBe(404);
  });
});
