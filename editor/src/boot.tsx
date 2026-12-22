import type { ComponentChildren, VNode } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { isRecord } from './state';

export type Signin = typeof import('./auth/AuthGate');

/**
 * Read `/api/auth/status` and write what this person may do to the host. A
 * missing or invalid status allows nothing. Returns whether somebody is signed in.
 */
export async function readRole(get: typeof fetch): Promise<boolean> {
  const s = await get('/api/auth/status').then((r) => (r.ok ? r.json() : null)).catch(() => null);
  const user = isRecord(s) && isRecord(s.user) ? s.user : null;
  const host = globalThis.__gesso;
  if (host) host.permissions = Array.isArray(user?.permissions) ? user.permissions : [];
  return !!user;
}

/** Waits for the permissions before showing the editor. An error allows nothing. */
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
  if (await readRole(get)) return show(app);
  const { AuthGate } = await load();
  show(
    <AuthGate>
      <WithRole get={get}>{app}</WithRole>
    </AuthGate>,
  );
}
