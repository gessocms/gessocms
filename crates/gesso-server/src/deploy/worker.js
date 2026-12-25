// Runs on Cloudflare, and only for the files that are too large to be a static
// asset: those are in an R2 bucket. Everything else is served without it.
import { disposition, prefix } from './files.js';

const SENT_ONLY_WITH_A_BODY = ['content-length', 'content-range', 'content-type'];

function headersOf(object, path) {
  const headers = new Headers();
  object.writeHttpMetadata(headers);
  headers.set('etag', object.httpEtag);
  headers.set('accept-ranges', 'bytes');
  headers.set('x-content-type-options', 'nosniff');
  headers.set('content-security-policy', "default-src 'none'; frame-ancestors 'none'");
  if (disposition[path]) headers.set('content-disposition', disposition[path]);
  return headers;
}

/** The first and last byte of an answer, from what the bucket says it sends. */
function span(range, size) {
  if (range.suffix !== undefined) {
    return [Math.max(0, size - range.suffix), size - 1];
  }
  const from = range.offset ?? 0;
  return [from, range.length === undefined ? size - 1 : from + range.length - 1];
}

async function fromBucket(request, bucket, path) {
  const key = prefix + path;
  if (request.method === 'HEAD') {
    const object = await bucket.head(key);
    if (!object) return null;
    const headers = headersOf(object, path);
    headers.set('content-length', String(object.size));
    return new Response(null, { headers });
  }
  const wanted = request.headers.get('range');
  // Several ranges at once may be answered with the whole file.
  const one = wanted !== null && /^bytes=(\d+-\d*|-\d+)$/.test(wanted.trim());
  // A range is only good for the file it was asked of.
  const of = request.headers.get('if-range');
  let object;
  try {
    object = await bucket.get(key, {
      onlyIf: request.headers,
      ...(one && of === null ? { range: request.headers } : {}),
    });
  } catch (error) {
    // R2 throws for a range that starts behind the end.
    const known = one ? await bucket.head(key) : null;
    if (!known) throw error;
    return new Response(null, {
      status: 416,
      headers: { 'content-range': `bytes */${known.size}` },
    });
  }
  if (!object) return null;
  const headers = headersOf(object, path);
  if (!object.body) {
    for (const name of SENT_ONLY_WITH_A_BODY) headers.delete(name);
    const asked = request.headers.has('if-none-match') || request.headers.has('if-modified-since');
    return new Response(null, { status: asked ? 304 : 412, headers });
  }
  if (one && of === null && object.range) {
    const [first, last] = span(object.range, object.size);
    headers.set('content-range', `bytes ${first}-${last}/${object.size}`);
    headers.set('content-length', String(last - first + 1));
    return new Response(object.body, { status: 206, headers });
  }
  headers.set('content-length', String(object.size));
  return new Response(object.body, { headers });
}

export default {
  async fetch(request, env) {
    if (request.method === 'GET' || request.method === 'HEAD') {
      const path = new URL(request.url).pathname;
      if (path.startsWith('/media/')) {
        const found = await fromBucket(request, env.FILES, path.slice(1));
        if (found) return found;
      }
    }
    // The page for an address that does not exist, or the file itself.
    return env.ASSETS.fetch(request);
  },
};
