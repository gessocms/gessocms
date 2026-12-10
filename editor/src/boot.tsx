import type { VNode } from 'preact';
import { isRecord, isRole } from './state';

export type Signin = typeof import('./auth/AuthGate');

/**
 * Renders `app` straight away for a signed-in user. Otherwise (signed out,
 * first-run setup, or the status call failing) loads the sign-in entry, which
 * re-checks the status itself and reports errors. Signed-in loads never fetch it.
 */
export async function boot(app: VNode, show: (v: VNode) => void, load: () => Promise<Signin>, get: typeof fetch = fetch) {
  const s = await get('/api/auth/status').then((r) => (r.ok ? r.json() : null)).catch(() => null);
  if (isRecord(s) && isRecord(s.user)) {
    const role = s.user.role;
    const host = globalThis.__gesso;
    if (host) host.role = isRole(role) ? role : 'viewer';
    return show(app);
  }
  const { AuthGate } = await load();
  show(<AuthGate>{app}</AuthGate>);
}
