import type { VNode } from 'preact';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { boot, readRole, WithRole, type Signin } from './boot';
import { can, canEdit } from './state';
import './state';

const showArrivals = vi.hoisted(() => vi.fn());
vi.mock('./auth/Arrivals', () => ({ showArrivals }));

const json = (body: unknown, init?: ResponseInit) => Promise.resolve(new Response(JSON.stringify(body), init));
const user = { id: 'u1', name: 'Ann', role: 'owner', permissions: ['edit', 'publish'] };
const viewer = { ...user, role: 'viewer', permissions: [] };

function isVNode(v: unknown): v is VNode {
  return !!v && typeof v === 'object' && 'type' in v && 'props' in v;
}

function run(get: typeof fetch) {
  const app = <p>app</p>;
  const shown: VNode[] = [];
  const AuthGate: Signin['AuthGate'] = ({ children }) => <div>{children}</div>;
  const load = vi.fn(() => Promise.resolve({ AuthGate }));
  return boot(app, (v) => shown.push(v), load, get).then(() => ({ app, shown, load, AuthGate }));
}

describe('boot', () => {
  beforeEach(() => {
    const host = globalThis.__gesso;
    if (host) host.permissions = [];
  });

  it('allows nothing until the server says what this person may do', () => {
    expect(canEdit()).toBe(false);
  });

  it('renders the app directly for a signed-in user, never loading sign-in', async () => {
    const get = vi.fn<typeof fetch>(() => json({ setupRequired: false, user }));
    const { app, shown, load } = await run(get);
    expect(load).not.toHaveBeenCalled();
    expect(shown).toEqual([app]);
    expect(get).toHaveBeenCalledTimes(1);
    expect(get.mock.calls[0]?.[0]).toBe('/api/auth/status');
    expect(can('publish')).toBe(true);
    expect(can('manageTeam')).toBe(false);
  });

  it('opens a reset link on the sign-in page even when signed in', async () => {
    vi.stubGlobal('location', { search: '?reset', hash: '#key' });
    const { app, shown, load } = await run(() => json({ setupRequired: false, user }));
    vi.unstubAllGlobals();
    expect(load).toHaveBeenCalledTimes(1);
    expect(shown).not.toEqual([app]);
  });

  it('opens a link for support on the sign-in page, whoever is signed in', async () => {
    vi.stubGlobal('location', { search: '?support', hash: '#token' });
    const { app, shown, load } = await run(() => json({ setupRequired: false, user }));
    vi.unstubAllGlobals();
    expect(load).toHaveBeenCalledTimes(1);
    expect(shown).not.toEqual([app]);
  });

  it.each([{ visit: { until: 1, look: true } }, { switch: { readOnly: true, offline: false, message: '' } }])('says what is different for now: %j', async (more) => {
    showArrivals.mockClear();
    await run(() => json({ setupRequired: false, user, ...more }));
    await vi.waitFor(() => expect(showArrivals).toHaveBeenCalledTimes(1));
    showArrivals.mockClear();
  });

  it('asks about a new browser beside the editor, never over the page of a reset link', async () => {
    const seen = () => json({ setupRequired: false, user, newBrowser: true });
    vi.stubGlobal('location', { search: '?reset', hash: '#key' });
    await run(seen);
    await vi.dynamicImportSettled();
    expect(showArrivals).not.toHaveBeenCalled();
    vi.stubGlobal('location', { search: '', hash: '' });
    await run(seen);
    await vi.waitFor(() => expect(showArrivals).toHaveBeenCalledTimes(1));
    vi.unstubAllGlobals();
  });

  it('allows a viewer nothing, so the Design tab stays read-only', async () => {
    const get = vi.fn<typeof fetch>(() => json({ setupRequired: false, user: viewer }));
    await run(get);
    expect(canEdit()).toBe(false);
  });

  const gated: [string, typeof fetch][] = [
    ['signed out', () => json({ setupRequired: false, user: null })],
    ['setup required', () => json({ setupRequired: true, user: null })],
    ['fetch failure', () => Promise.reject(new TypeError('offline'))],
    ['malformed JSON', () => Promise.resolve(new Response('{nope'))],
    ['non-object JSON', () => json(null)],
    ['user of the wrong type', () => json({ setupRequired: false, user: 'ann' })],
    ['non-OK response', () => json({ setupRequired: false, user }, { status: 500 })],
  ];
  it.each(gated)('loads sign-in once and wraps the app in WithRole: %s', async (_name, get) => {
    const { app, shown, load, AuthGate } = await run(get);
    expect(load).toHaveBeenCalledTimes(1);
    expect(shown).toHaveLength(1);
    expect(shown[0]?.type).toBe(AuthGate);
    const inner = shown[0]?.props.children;
    expect(isVNode(inner)).toBe(true);
    if (!isVNode(inner)) return;
    expect(inner.type).toBe(WithRole);
    expect(inner.props.children).toBe(app);
    expect(canEdit()).toBe(false);
  });

  it('does not trust a status whose permissions are not a list', async () => {
    await readRole(() => json({ setupRequired: false, user: { ...user, permissions: 'edit' } }));
    expect(canEdit()).toBe(false);
  });

  it('keeps canEdit false after the sign-in path reads a viewer status', async () => {
    await run(() => json({ setupRequired: false, user: null }));
    expect(canEdit()).toBe(false);
    const viewerGet = vi.fn<typeof fetch>(() =>
      json({ setupRequired: false, user: viewer }),
    );
    await readRole(viewerGet);
    expect(canEdit()).toBe(false);
  });

  it('allows nothing after a failed status read', async () => {
    const host = globalThis.__gesso;
    if (host) host.permissions = ['edit'];
    await readRole(() => Promise.reject(new TypeError('offline')));
    expect(canEdit()).toBe(false);
  });
});
