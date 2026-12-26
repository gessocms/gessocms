// The programs that the docs show do what the docs say. Commands and requests are run by crates/gesso/tests/docs.rs.
import assert from 'node:assert/strict';
import { createHmac } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { stripTypeScriptTypes } from 'node:module';
import { test } from 'node:test';

const example = (page: string, kind: string): string => {
  const text = readFileSync(new URL(`../../../docs-site/content/${page}`, import.meta.url), 'utf8');
  const [, code] = new RegExp(`^\`\`\`${kind}\\n(.*?)^\`\`\`$`, 'ms').exec(text) ?? [];
  assert.ok(code, `${page} has an example in ${kind}`);
  return code;
};
const load = (code: string) => import(`data:text/javascript,${encodeURIComponent(code)}`);

test('the example of the client reads, writes and publishes', async () => {
  const seen: string[] = [];
  const item = { id: '01J', slug: 'second', revision: 1, state: 'draft', data: {} };
  const server = createServer((asked, answer) => {
    const { pathname } = new URL(asked.url!, 'http://localhost');
    seen.push(`${asked.method} ${pathname}${asked.headers.authorization ? ' with the key' : ''}`);
    asked.resume();
    const list = asked.method === 'GET';
    answer.end(JSON.stringify({ data: list ? [item] : item, ...(list && { page: { limit: 100, nextCursor: null } }) }));
  });
  await new Promise<void>((up) => server.listen(0, '127.0.0.1', up));
  try {
    const { port } = server.address() as { port: number };
    const code = stripTypeScriptTypes(example('build/write-api.md', 'ts'))
      .replace("'@gessocms/client'", `'${new URL('../dist/index.js', import.meta.url)}'`)
      .replace('https://www.example.com', `http://127.0.0.1:${port}`)
      .replace('process.env.GESSO_KEY', "'gso_test'");
    await load(code);
  } finally {
    server.close();
  }
  const manage = '/api/v1/manage';
  assert.deepEqual(seen, [
    'GET /api/v1/collections/posts/items',
    `POST ${manage}/collections/posts/items with the key`,
    `PATCH ${manage}/collections/posts/items/01J with the key`,
    `POST ${manage}/collections/posts/items/01J/publish with the key`,
    `GET ${manage}/pages with the key`,
  ]);
});

test('the example for webhooks takes only what is signed and new', async () => {
  const { verified } = await load(example('build/webhooks.md', 'js'));
  const body = Buffer.from('{"event":"item.published"}');
  const signed = (time: number, secret = 'whsec') => `t=${time},v1=${createHmac('sha256', secret).update(`${time}.`).update(body).digest('hex')}`;
  const now = Math.floor(Date.now() / 1000);
  assert.equal(verified(signed(now), body, 'whsec'), true);
  assert.equal(verified(signed(now, 'another'), body, 'whsec'), false);
  assert.equal(verified(signed(now - 600), body, 'whsec'), false);
  assert.equal(verified(signed(now), Buffer.from('{}'), 'whsec'), false);
  assert.equal(verified(undefined, body, 'whsec'), false);
});
