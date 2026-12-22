import type { ComponentChildren, VNode } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { isRecord, isRole } from './state';

export type Signin = typeof import('./auth/AuthGate');

/** Read `/api/auth/status` and write the host role. Missing/invalid status is viewer. */
export async function readRole(get: typeof fetch): Promise<void> {
  const s = await get('/api/auth/status').then((r) => (r.ok ? r.json() : null)).catch(() => null);
  const role = isRecord(s) && isRecord(s.user) ? s.user.role : null;
  const host = globalThis.__gesso;
  if (host) host.role = isRole(role) ? role : 'viewer';
}

/** Waits for a role before showing the editor. Fail-closed: errors become viewer. */
export function WithRole({ get, children }: { get: typeof fetch; children: ComponentChildren }) {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    void readRole(get).then(() => setReady(true));
  }, [get]);
  return ready ? <>{children}</> : null;
}

/**
 * Renders `app` straight away for a signed-in user. Otherwise (signed out,
 * first-run setup, or the status call failing) loads the sign-in entry, which
 * re-checks the status itself and reports errors. Signed-in loads never fetch it.
 */
export async function boot(app: VNode, show: (v: VNode) => void, load: () => Promise<Signin>, get: typeof fetch = fetch) {
  const s = await get('/api/auth/status').then((r) => (r.ok ? r.json() : null)).catch(() => null);
  // A reset link is for the sign-in page, whoever is signed in here.
  if (isRecord(s) && isRecord(s.user) && !globalThis.location?.search.startsWith('?reset')) {
    const role = s.user.role;
    const host = globalThis.__gesso;
    if (host) host.role = isRole(role) ? role : 'viewer';
    return show(app);
  }
  const { AuthGate } = await load();
  show(
    <AuthGate>
      <WithRole get={get}>{app}</WithRole>
    </AuthGate>,
  );
}
