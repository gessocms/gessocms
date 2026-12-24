// Connecting an AI app: the app sends a person to the editor, gets a code, asks about the site and is
// disconnected. The app is a small server on this computer; nothing talks to a real one.
import { createHash, randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { Browser } from 'playwright-core';
import { withSite } from './parity.ts';

/** An app that describes itself, and keeps what it is sent back with. */
export async function startApp(name: string) {
  let own = '';
  const back: URLSearchParams[] = [];
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? '/', own);
    if (url.pathname === '/app.json') {
      response.setHeader('content-type', 'application/json');
      response.end(JSON.stringify({
        client_id: `${own}/app.json`, client_name: name, redirect_uris: ['http://localhost/callback'], token_endpoint_auth_method: 'none',
      }));
      return;
    }
    if (url.pathname === '/callback') back.push(url.searchParams);
    response.setHeader('content-type', 'text/html');
    response.end('<!doctype html><title>App</title><h1>Back in the app</h1>');
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  own = `http://localhost:${(server.address() as AddressInfo).port}`;
  return { own, back, stop: () => new Promise((done) => { server.close(done); server.closeAllConnections(); }) };
}

/** What an app does before it opens the browser. */
export function beginning(base: string, app: string) {
  const verifier = randomBytes(32).toString('base64url');
  const state = randomBytes(8).toString('hex');
  const query = new URLSearchParams({
    response_type: 'code', client_id: `${app}/app.json`, redirect_uri: `${app}/callback`, state, resource: `${base}/mcp`,
    code_challenge: createHash('sha256').update(verifier).digest('base64url'), code_challenge_method: 'S256',
  });
  return { verifier, state, address: `${base}/oauth/authorize?${query}` };
}

export async function ask(base: string, token: string, message: Record<string, unknown>) {
  const response = await fetch(`${base}/mcp`, {
    method: 'POST',
    headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json', accept: 'application/json, text/event-stream' },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, ...message }),
  });
  return { status: response.status, body: await response.json().catch(() => null) };
}

const OVERVIEW = { method: 'tools/call', params: { name: 'get_site', arguments: {} } };

export function connectAnApp(browser: Browser, bin: string) {
  return withSite(browser, bin, 'blank', async ({ base, editor }) => {
    const app = await startApp('Test App');
    try {
      // Without a token the app is told where to begin.
      const refused = await fetch(`${base}/mcp`, { method: 'POST', body: '{}' });
      const sent = refused.headers.get('www-authenticate')?.includes('resource_metadata=') ?? false;

      // Said no: the app hears it, and nothing is connected.
      const no = beginning(base, app.own);
      await editor.goto(no.address);
      const title = await editor.getByRole('heading', { level: 1 }).innerText();
      const levels = await editor.getByRole('radio').count();
      await editor.getByRole('button', { name: 'Cancel' }).click();
      await editor.getByRole('heading', { name: 'Back in the app' }).waitFor();
      const denied = app.back[0].get('error');

      // Said yes, then the app gets its token.
      const yes = beginning(base, app.own);
      await editor.goto(yes.address);
      await editor.getByRole('button', { name: 'Connect', exact: true }).click();
      await editor.getByRole('heading', { name: 'Back in the app' }).waitFor();
      const reply = app.back[1];
      const answer = await fetch(`${base}/oauth/token`, {
        method: 'POST',
        body: new URLSearchParams({
          grant_type: 'authorization_code', code: reply.get('code') ?? '', code_verifier: yes.verifier,
          client_id: `${app.own}/app.json`, redirect_uri: `${app.own}/callback`, resource: `${base}/mcp`,
        }),
      });
      const { access_token: token } = await answer.json() as { access_token: string };
      const overview = await ask(base, token, OVERVIEW);
      const text: string = overview.body.result.content[0].text;

      // The person sees it, and takes it away again.
      await editor.goto(`${base}/editor/?tab=AI%20apps`);
      const row = editor.getByRole('listitem').filter({ has: editor.getByRole('button', { name: 'Disconnect Test App' }) });
      const listed = await row.locator('strong').innerText();
      await row.getByRole('button').click();
      await editor.getByRole('dialog').getByRole('button', { name: 'Disconnect', exact: true }).click();
      await editor.getByText('Test App is disconnected.').waitFor();
      const after = (await ask(base, token, OVERVIEW)).status;

      // A key, for an app that cannot sign in.
      await editor.getByRole('button', { name: 'Make a key' }).click();
      await editor.getByLabel('Name').fill('A script');
      await editor.getByRole('button', { name: 'Make key' }).click();
      const header = await editor.getByLabel('Header with the key').inputValue();
      const withKey = (await ask(base, header.replace('Authorization: Bearer ', ''), OVERVIEW)).status;
      await editor.getByRole('button', { name: 'I’ve saved it' }).click();
      const shownAgain = await editor.getByLabel('Header with the key').count();
      const keyListed = await editor.getByRole('button', { name: 'Disconnect A script' }).count();
      return {
        sent, title, levels, denied, state: reply.get('state') === yes.state, overview: text.startsWith('site '), listed, after, withKey,
        shownAgain, keyListed,
      };
    } finally {
      await app.stop();
    }
  }, ['--connect-test-allow-loopback']);
}
