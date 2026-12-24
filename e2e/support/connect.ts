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
  let id = '';
  const back: URLSearchParams[] = [];
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? '/', own);
    if (url.pathname === '/app.json') {
      response.setHeader('content-type', 'application/json');
      response.end(JSON.stringify({
        client_id: id, client_name: name, redirect_uris: ['http://localhost/callback'], token_endpoint_auth_method: 'none',
      }));
      return;
    }
    if (url.pathname === '/callback') back.push(url.searchParams);
    response.setHeader('content-type', 'text/html');
    response.end('<!doctype html><title>App</title><h1>Back in the app</h1>');
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  const { port } = server.address() as AddressInfo;
  own = `http://localhost:${port}`;
  // The number, because a name can also stand for the other loopback address.
  id = `http://127.0.0.1:${port}/app.json`;
  return { own, id, back, stop: () => new Promise((done) => { server.close(done); server.closeAllConnections(); }) };
}

/** What an app does before it opens the browser. */
export function beginning(base: string, app: { id: string; own: string }) {
  const verifier = randomBytes(32).toString('base64url');
  const state = randomBytes(8).toString('hex');
  const query = new URLSearchParams({
    response_type: 'code', client_id: app.id, redirect_uri: `${app.own}/callback`, state, resource: `${base}/mcp`,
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
      const no = beginning(base, app);
      await editor.goto(no.address);
      const title = await editor.getByRole('heading', { level: 1 }).innerText();
      const levels = await editor.getByRole('radio').count();
      await editor.getByRole('button', { name: 'Cancel' }).click();
      await editor.getByRole('heading', { name: 'Back in the app' }).waitFor();
      const denied = app.back[0].get('error');

      // A request with a mistake in it stays on the page until the person presses a button.
      const faulty = beginning(base, app).address.replace('response_type=code', 'response_type=x');
      await editor.goto(faulty);
      await editor.getByRole('heading', { name: 'This app cannot be connected' }).waitFor();
      await editor.waitForTimeout(500);
      const stayed = editor.url().startsWith(base) && app.back.length === 1;
      await editor.getByRole('button', { name: 'Go back to localhost' }).click();
      await editor.getByRole('heading', { name: 'Back in the app' }).waitFor();
      const mistake = app.back[1].get('error');

      // Said yes, by somebody who has to sign in first. Then the app gets its token.
      const yes = beginning(base, app);
      await editor.context().clearCookies();
      await editor.goto(yes.address);
      await editor.getByLabel('Email').fill('owner@gesso.test');
      await editor.getByLabel('Password', { exact: true }).fill('e2e-owner-password');
      await editor.getByRole('button', { name: 'Sign in', exact: true }).click();
      await editor.getByRole('button', { name: 'Connect', exact: true }).click();
      await editor.getByRole('heading', { name: 'Back in the app' }).waitFor();
      const reply = app.back[2];
      const answer = await fetch(`${base}/oauth/token`, {
        method: 'POST',
        body: new URLSearchParams({
          grant_type: 'authorization_code', code: reply.get('code') ?? '', code_verifier: yes.verifier,
          client_id: app.id, redirect_uri: `${app.own}/callback`, resource: `${base}/mcp`,
        }),
      });
      const { access_token: token } = await answer.json() as { access_token: string };
      const overview = await ask(base, token, OVERVIEW);
      const text: string = overview.body.result.content[0].text;

      // The next time, the page offers to replace it. Not by itself: this app runs on a computer.
      await editor.goto(beginning(base, app).address);
      const replace = await editor.getByRole('checkbox', { name: /^Replace my connection from / }).isChecked();

      // The person sees it, and takes it away again.
      await editor.goto(`${base}/editor/?tab=AI%20apps`);
      const row = editor.getByRole('listitem').filter({ has: editor.getByRole('button', { name: /^Disconnect Test App, You, connected / }) });
      const listed = await row.locator('strong').innerText();
      await row.getByRole('button').click();
      await editor.getByRole('dialog').getByRole('button', { name: 'Disconnect', exact: true }).click();
      await editor.getByText('Test App is disconnected.').waitFor();
      const after = (await ask(base, token, OVERVIEW)).status;

      // A key, for an app that cannot sign in.
      await editor.getByRole('button', { name: 'Make a key' }).click();
      await editor.getByLabel('Name').fill('A script');
      await editor.getByRole('button', { name: 'Make key' }).click();
      const header = await editor.getByRole('textbox', { name: 'Header with the key' }).inputValue();
      const withKey = (await ask(base, header.replace('Authorization: Bearer ', ''), OVERVIEW)).status;
      await editor.getByRole('button', { name: 'I’ve saved it' }).click();
      const shownAgain = await editor.getByRole('textbox', { name: 'Header with the key' }).count();
      const keyListed = await editor.getByRole('button', { name: /^Disconnect A script, You, / }).count();

      // A new password can take away what was connected, and offers it by itself.
      await editor.getByRole('button', { name: 'Account' }).first().click();
      await editor.getByRole('button', { name: /Password and recovery/ }).click();
      const offered = await editor.getByRole('checkbox', { name: 'Also disconnect my 1 AI app or key' }).isChecked();
      await editor.getByLabel('Current password').fill('e2e-owner-password');
      await editor.getByLabel('New password').fill('e2e-owner-password-2');
      await editor.getByLabel('Confirm password').fill('e2e-owner-password-2');
      await editor.getByRole('button', { name: 'Save password' }).click();
      await editor.getByRole('heading', { name: 'Save your recovery key' }).waitFor();
      const keyAfter = (await ask(base, header.replace('Authorization: Bearer ', ''), OVERVIEW)).status;

      // Signing out one device can take them away as well.
      await editor.keyboard.press('Escape');
      const elsewhere = await browser.newContext();
      const other = await elsewhere.newPage();
      await other.goto(`${base}/editor/`);
      await other.getByLabel('Email').fill('owner@gesso.test');
      await other.getByLabel('Password', { exact: true }).fill('e2e-owner-password-2');
      await other.getByRole('button', { name: 'Sign in', exact: true }).click();
      await other.getByRole('button', { name: 'Account' }).first().waitFor();
      await elsewhere.close();
      await editor.goto(`${base}/editor/?tab=AI%20apps`);
      await editor.getByRole('button', { name: 'Make a key' }).click();
      await editor.getByLabel('Name').fill('Another script');
      await editor.getByRole('button', { name: 'Make key' }).click();
      const second = await editor.getByRole('textbox', { name: 'Header with the key' }).inputValue();
      await editor.getByRole('button', { name: 'I’ve saved it' }).click();
      await editor.getByRole('button', { name: 'Account' }).first().click();
      await editor.getByRole('button', { name: /^Devices/ }).click();
      await editor.getByRole('checkbox', { name: 'When I sign out a session, also disconnect my 1 AI app or key' }).waitFor();
      let question = '';
      editor.once('dialog', (dialog) => { question = dialog.message(); void dialog.accept(); });
      await editor.getByRole('button', { name: 'Sign out session' }).click();
      await editor.getByText('Session signed out. Your 1 AI app or key was disconnected.').waitFor();
      const asked = question.includes('Your 1 AI app or key will be disconnected too.');
      const secondAfter = (await ask(base, second.replace('Authorization: Bearer ', ''), OVERVIEW)).status;
      return {
        stayed, mistake, replace, offered, keyAfter, asked, secondAfter,
        sent, title, levels, denied, state: reply.get('state') === yes.state, overview: text.startsWith('site '), listed, after, withKey,
        shownAgain, keyListed,
      };
    } finally {
      await app.stop();
    }
  }, ['--connect-test-allow-loopback']);
}
