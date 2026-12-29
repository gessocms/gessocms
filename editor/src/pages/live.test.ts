import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { postPublish, postUnpublish } from './api';
import { describe as hostLine } from './Deploy';
import { addressDoubt, deployLine, frontLine, saveSite } from './liveApi';
import { addressNote } from './PageAddress';

const ask = vi.hoisted(() => vi.fn());
vi.mock('./ApprovalDialog', () => ({ askForApproval: ask }));

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

beforeEach(() => vi.stubGlobal('document', { cookie: 'gesso_csrf=tok' }));
afterEach(() => vi.unstubAllGlobals());

it('tells a publish that reached visitors from one that did not', async () => {
  const live = { publishedAt: 5, staticExport: 'ok', error: null, path: '/a/', url: 'https://x.test/a/' };
  expect(await postPublish('p', '', async () => json(live), {})).toMatchObject({
    staticExport: 'ok', error: null, path: '/a/', url: 'https://x.test/a/',
  });
  const full = { publishedAt: 5, staticExport: 'failed', error: 'The disk of the server is full.', path: '/a/', url: null };
  expect(await postPublish('p', '', async () => json(full), {})).toMatchObject({
    staticExport: 'failed', error: 'The disk of the server is full.',
  });
  const offline = { publishedAt: null, staticExport: 'building', error: null };
  expect(await postUnpublish('p', '', async () => json(offline))).toMatchObject({
    staticExport: 'building', error: null, path: null, url: null,
  });
});

it('describes a deploy in words', () => {
  expect(deployLine(null)).toBe('');
  expect(deployLine({ state: 'running', kind: 'netlify', progress: { done: 3, total: 12 } }))
    .toBe('Sending to Netlify: 3 of 12 files');
  expect(deployLine({ state: 'running', kind: 'netlify' })).toBe('Sending to Netlify…');
  expect(deployLine({ state: 'failed', kind: 's3', error: 'The bucket refused access.' }))
    .toBe('Sending to S3 or R2 failed. The bucket refused access.');
  expect(deployLine({ state: 'outdated', kind: 'webhook' })).toContain('The deploy webhook still has the previous version.');
  expect(deployLine({ state: 'failed', kind: 's3', error: null })).toContain('An owner can see why');
});

it('shows the state of every host, set up or not', () => {
  const row = { kind: 'netlify' as const, config: {}, configured: true, autoDeploy: true };
  expect(hostLine(undefined)).toEqual(['off', 'Not set up']);
  expect(hostLine(row)).toEqual(['off', 'Ready, never deployed']);
  expect(hostLine({ ...row, lastStatus: 'failed', lastError: 'Out of credits' }))
    .toEqual(['failed', 'Last deploy failed. Out of credits']);
  expect(hostLine({ ...row, lastStatus: 'success', lastDeployedAt: 1, outdated: true })[0]).toBe('waiting');
  expect(hostLine({ ...row, lastStatus: 'success', lastDeployedAt: 1 })[0]).toBe('ok');
});

it('repeats what the server says about a public address it refuses', async () => {
  vi.stubGlobal('__gesso', { permissions: ['manageSettings'] });
  vi.stubGlobal('fetch', async () =>
    json({ error: 'validation', field: 'publicUrl', message: 'Enter an address like https://www.example.com.' }, 422));
  await expect(saveSite('s', { publicUrl: 'x y' })).rejects.toMatchObject({
    field: 'publicUrl', message: 'Enter an address like https://www.example.com.',
  });
});

it('asks about a public address that nobody can open', () => {
  for (const typed of ['casalume', 'https://casalume/', ' http://intranet ']) {
    expect(addressDoubt(typed)).toContain('has no ending such as .com');
  }
  for (const typed of ['', 'www.casa-lume.example', 'https://203.0.113.7', 'http://[2001:db8::1]', 'http://localhost:4848', 'not an address', 'http://a b']) {
    expect(addressDoubt(typed)).toBe('');
  }
});

it('says what is at the front of the site after a page went offline', () => {
  expect(frontLine({ front: 'Projects', live: 3 })).toBe('Your home page is “Projects”.');
  expect(frontLine({ front: null, live: 2 })).toContain('a list of its pages');
  expect(frontLine({ front: null, live: 0 })).toContain('No page is live now');
});

it('says when a new address of a live page counts', () => {
  const live = { path: '/about/', url: null, open: '/about/', home: false, pages: [], front: null, live: 1 };
  expect(addressNote(live, 'team')).toBe('Visitors find this page at /team/ once you publish it again. /about/ will lead there.');
  expect(addressNote(live, 'about')).toBe('');
  expect(addressNote({ ...live, path: null }, 'team')).toBe('');
});

it('asks for a reason when the address needs an approval', async () => {
  globalThis.__gesso!.permissions = ['manageSettings'];
  vi.stubGlobal('fetch', async () => json({ error: 'approval_required', message: 'Approval is needed.' }, 409));
  ask.mockResolvedValue(undefined);
  expect(await saveSite('s', { publicUrl: 'https://x.test' })).toBeUndefined();
  expect(ask).toHaveBeenCalledWith(null, expect.any(Function), undefined);
});
