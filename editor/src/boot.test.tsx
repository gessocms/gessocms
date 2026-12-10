import type { VNode } from 'preact';
import { describe, expect, it, vi } from 'vitest';
import { boot, type Signin } from './boot';
import './state';

const json = (body: unknown, init?: ResponseInit) => Promise.resolve(new Response(JSON.stringify(body), init));
const user = { id: 'u1', name: 'Ann', role: 'owner' };

function run(get: typeof fetch) {
  const app = <p>app</p>;
  const shown: VNode[] = [];
  const AuthGate: Signin['AuthGate'] = ({ children }) => <div>{children}</div>;
  const load = vi.fn(() => Promise.resolve({ AuthGate }));
  return boot(app, (v) => shown.push(v), load, get).then(() => ({ app, shown, load, AuthGate }));
}

describe('boot', () => {
  it('renders the app directly for a signed-in user, never loading sign-in', async () => {
    const get = vi.fn<typeof fetch>(() => json({ setupRequired: false, user }));
    const { app, shown, load } = await run(get);
    expect(load).not.toHaveBeenCalled();
    expect(shown).toEqual([app]);
    expect(get).toHaveBeenCalledTimes(1);
    expect(get.mock.calls[0]?.[0]).toBe('/api/auth/status');
    expect(globalThis.__gesso?.role).toBe('owner');
  });

  it('records a viewer role so the Design tab stays read-only', async () => {
    const get = vi.fn<typeof fetch>(() => json({ setupRequired: false, user: { ...user, role: 'viewer' } }));
    await run(get);
    expect(globalThis.__gesso?.role).toBe('viewer');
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
  it.each(gated)('loads sign-in once and renders AuthGate: %s', async (_name, get) => {
    const { app, shown, load, AuthGate } = await run(get);
    expect(load).toHaveBeenCalledTimes(1);
    expect(shown).toHaveLength(1);
    expect(shown[0]?.type).toBe(AuthGate);
    expect(shown[0]?.props.children).toBe(app);
  });
});
