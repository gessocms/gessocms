import type { ComponentChildren, VNode } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { isRecord } from './state';

export type Signin = typeof import('./auth/AuthGate');

/** Who this is and what they may do. A missing or invalid list allows nothing. */
function signIn({ id, permissions, places, ai }: Record<string, unknown>): void {
  const host = globalThis.__gesso;
  if (!host) return;
  host.permissions = Array.isArray(permissions) ? permissions : [];
  host.places = Array.isArray(places) ? places : undefined;
  host.user = typeof id === 'string' ? id : '';
  host.ai = ai === true;
}

/** A link with a key after `#` is for the sign-in page, whoever is signed in here. */
const resetting = () => /^\?(reset|support)/.test(globalThis.location?.search ?? '');

/** A new browser, a visitor, a closed site, or somebody back from the identity provider: rare, so its code comes when it is needed. */
function arrivals(status: Record<string, unknown>): void {
  const url = './arrivals.js';
  void (import.meta.env.DEV ? import('./auth/Arrivals') : import(/* @vite-ignore */ url))
    .then((m) => m.showArrivals(status), () => {});
}

/**
 * Read `/api/auth/status` and write what this person may do to the host. A
 * missing or invalid status allows nothing. Returns whether somebody is signed in.
 */
export async function readRole(get: typeof fetch): Promise<boolean> {
  const s = await get('/api/auth/status').then((r) => (r.ok ? r.json() : null)).catch(() => null);
  const user = isRecord(s) && isRecord(s.user) ? s.user : null;
  signIn(user ?? {});
  // Not over the page of a reset link, which can be for somebody else.
  if (user && s && !resetting() && (s.newBrowser || s.visit || s.switch || globalThis.location?.search.includes('sso='))) arrivals(s);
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
  if ((await readRole(get)) && !resetting()) return show(app);
  const { AuthGate } = await load();
  show(
    <AuthGate>
      <WithRole get={get}>{app}</WithRole>
    </AuthGate>,
  );
}
