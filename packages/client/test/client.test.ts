import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createServer, type IncomingMessage } from 'node:http';
import { after, beforeEach, test } from 'node:test';
import { createClient, GessoError } from '../dist/index.js';

interface Seen {
  method: string;
  url: string;
  headers: IncomingMessage['headers'];
  body: string;
}
type Answer = { status?: number; headers?: Record<string, string>; json?: unknown };

const seen: Seen[] = [];
let answers: Answer[] = [];
const server = createServer(async (asked, answer) => {
  let body = '';
  for await (const part of asked) body += part;
  seen.push({ method: asked.method!, url: decodeURIComponent(asked.url!), headers: asked.headers, body });
  const { status = 200, headers = {}, json } = answers.shift() ?? { json: { data: {} } };
  answer.writeHead(status, headers);
  answer.end(json === undefined ? '' : JSON.stringify(json));
});
await new Promise<void>((up) => server.listen(0, '127.0.0.1', up));
const { port } = server.address() as { port: number };
const url = `http://127.0.0.1:${port}/editor/`;
const gesso = createClient({ url, key: 'gso_test' });

beforeEach(() => {
  seen.length = 0;
  answers = [];
});
after(() => server.close());

const list = (data: unknown[], nextCursor: string | null = null) => ({ json: { data, page: { limit: 100, nextCursor } } });

test('what is online is asked for without the key', async () => {
  answers = [list([{ id: '1' }])];
  await gesso.items('posts', { filter: { price: { gte: 10, lt: 20 }, color: 'red' }, sort: '-price', expand: ['author.photo', 'cover'] });
  assert.equal(seen[0]!.url, '/api/v1/collections/posts/items?sort=-price&expand=author.photo,cover&filter[price][gte]=10&filter[price][lt]=20&filter[color]=red');
  await gesso.items('posts', { filter: { 'author.name': 'Ida' }, anyOf: [{ price: { lt: 10 }, color: 'red' }, { color: 'blue' }] });
  assert.equal(seen[1]!.url, '/api/v1/collections/posts/items?filter[author.name]=Ida&anyOf[1][price][lt]=10&anyOf[1][color]=red&anyOf[2][color]=blue');
  assert.equal(seen[0]!.headers.authorization, undefined);
});

test('a list goes on to its end', async () => {
  answers = [list([1, 2], 'more'), list([3])];
  const all = await Array.fromAsync(gesso.allItems('posts', { sort: 'slug' }));
  assert.deepEqual(all, [1, 2, 3]);
  assert.equal(seen[1]!.url, '/api/v1/collections/posts/items?limit=100&sort=slug&cursor=more');
});

test('what is not there is undefined, and other refusals are errors', async () => {
  answers = [{ status: 404, json: { error: 'not_found', message: 'No.' } }, { status: 412, json: { code: 'changed', detail: 'Somebody changed it.', revision: 7 } }];
  assert.equal(await gesso.page('/docs/setup/'), undefined);
  assert.equal(seen[0]!.url, '/api/v1/pages/docs/setup');
  await assert.rejects(gesso.manage.items('posts').change('first', { data: { title: 'x' } }, { revision: 6 }), (cause) => {
    assert.ok(cause instanceof GessoError);
    assert.deepEqual([cause.status, cause.code, cause.message, cause.problem.revision], [412, 'changed', 'Somebody changed it.', 7]);
    return true;
  });
  assert.equal(seen[1]!.headers['if-match'], '"6"');
  assert.equal(seen[1]!.headers.authorization, 'Bearer gso_test');
});

test('a busy site is asked again, under the same name', async () => {
  answers = [{ status: 429, headers: { 'retry-after': '1' } }, { status: 201, json: { data: { id: '1' } } }];
  assert.deepEqual(await gesso.manage.pages.create({ title: 'A', slug: 'a' }), { id: '1' });
  assert.equal(seen.length, 2);
  assert.ok(seen[0]!.headers['idempotency-key']);
  assert.equal(seen[0]!.headers['idempotency-key'], seen[1]!.headers['idempotency-key']);
});

test('a page below another is one part of the address', async () => {
  answers = [{ json: { data: { id: '1' } } }, { status: 204 }];
  await gesso.manage.pages.get('docs/setup');
  await gesso.manage.pages.trash('1', { revision: 3 });
  assert.deepEqual(seen.map(({ method }) => method), ['GET', 'DELETE']);
  assert.equal(seen[0]!.url, '/api/v1/manage/pages/docs/setup');
});

test('a file is sent as a form', async () => {
  answers = [{ status: 201, json: { data: { id: '1' } } }];
  await gesso.manage.media.upload(new Blob(['hello']), 'a.txt');
  assert.match(seen[0]!.headers['content-type']!, /^multipart\/form-data; boundary=/);
  assert.match(seen[0]!.body, /name="file"; filename="a.txt"/);
});

test('a key is not sent where others can read it, and is needed to write', async () => {
  assert.throws(() => createClient({ url: 'http://example.com', key: 'gso_test' }), /https/);
  await assert.rejects(createClient({ url }).manage.pages.list(), /needs a key/);
  assert.equal(seen.length, 0);
});

test('a preview sends the token of the link in a header, and no key', async () => {
  const asked: Request[] = [];
  const gesso = createClient({
    url,
    key: 'gso_test',
    fetch: async (to, how) => {
      asked.push(new Request(to, how));
      return Response.json({ data: { type: 'item', path: '/blog/bread/', expiresAt: 1, collection: 'posts', item: { slug: 'bread' } } });
    },
  });
  const draft = await gesso.preview('secret', { path: 'blog/bread', expand: ['cover'] });
  assert.ok(draft?.type === 'item');
  assert.equal(draft.item.slug, 'bread');
  const [one] = asked;
  assert.equal(one!.url, `${new URL(url).origin}/api/v1/preview?path=blog%2Fbread&expand=cover`);
  assert.equal(one!.headers.get('x-gesso-preview'), 'secret');
  assert.equal(one!.headers.get('authorization'), null);
});

test('every request is one that the API describes, and none is missing', async () => {
  const described = JSON.parse(readFileSync(new URL('../../../crates/gesso-server/src/manage/openapi.json', import.meta.url), 'utf8'));
  const known = Object.entries<object>(described.paths).flatMap(([path, methods]) =>
    Object.keys(methods).filter((method) => method !== 'parameters').map((method) => `${method.toUpperCase()} ${path.replace(/\{\w+\}/g, '*')}`));
  const asked = new Set<string>();
  const { manage } = createClient({
    url,
    key: 'gso_test',
    fetch: async (to, how) => {
      asked.add(`${how!.method} ${new URL(String(to)).pathname.replace(/ID\d?/g, '*')}`);
      return Response.json({ data: {} });
    },
  });
  const item = manage.items('ID');
  // Whatever a method takes, these are ids that the address holds.
  const call = async (part: object) => {
    for (const [name, value] of Object.entries(part)) {
      if (name === 'upload') await value(new Blob(['x']));
      else if (typeof value === 'object') await call(value);
      else if (/^all/.test(name) || name === 'items') continue;
      else if (name === 'schedule') await value('ID', '2030-01-01T09:00:00Z');
      else if (name === 'list' || name === 'whoami' || name === 'status' || name === 'manifest') await value();
      else if (/^(create|set)$/.test(name)) await value({});
      else if (name === 'get' && part === manage.menu) await value();
      else await value('ID', /^(goBack|changeField|deleteField|read)$/.test(name) ? 'ID2' : {});
    }
  };
  await call(manage);
  await call(item);
  const only = '/api/v1/manage/openapi.json';
  assert.deepEqual([...asked].sort(), known.filter((one) => !one.endsWith(only)).sort());
});
