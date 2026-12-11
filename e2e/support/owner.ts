import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { surfaceOf } from '@e2e-dev/web';
import { engine } from './engine.ts';

const COOKIE_FILE = join(tmpdir(), 'gesso-e2e-owner-cookies.json');

const AUTHENTICATOR = {
  protocol: 'ctap2' as const,
  transport: 'internal' as const,
  hasResidentKey: true,
  hasUserVerification: true,
  isUserVerified: true,
  automaticPresenceSimulation: true,
};

type Screen = {
  getByLabel: (name: string) => { fill: (value: string) => Promise<unknown> };
  getByRole: (role: string, name: string) => { tap: () => Promise<unknown> };
};

/** Create the first-run owner, restore a session cookie, or sign in. */
export async function ensureOwner(
  app: { open: (path: string) => Promise<unknown> },
  screen: Screen,
  name: string,
): Promise<void> {
  await app.open('/editor/');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  const page = live.page();
  const context = live.context();

  if (existsSync(COOKIE_FILE)) {
    try {
      const cookies = JSON.parse(readFileSync(COOKIE_FILE, 'utf8')) as Awaited<
        ReturnType<typeof context.cookies>
      >;
      await context.addCookies(cookies);
      await page.reload();
    } catch {
      // Stale cookies; fall through to the UI.
    }
  }

  const status = (await page.evaluate(async () => {
    const res = await fetch('/api/auth/status');
    return res.json();
  })) as { setupRequired: boolean; user: unknown };

  if (status.user) {
    writeFileSync(COOKIE_FILE, JSON.stringify(await context.cookies()));
    return;
  }

  const cdp = await context.newCDPSession(page);
  await cdp.send('WebAuthn.enable');
  await cdp.send('WebAuthn.addVirtualAuthenticator', { options: AUTHENTICATOR });

  if (status.setupRequired) {
    await screen.getByLabel('Your name').fill(name);
    await screen.getByRole('button', 'Create passkey').tap();
  } else {
    await screen.getByRole('button', 'Sign in with passkey').tap();
  }

  await page.waitForFunction(() =>
    fetch('/api/auth/status')
      .then((r) => r.json())
      .then((j: { user?: unknown }) => Boolean(j.user)),
  );
  writeFileSync(COOKIE_FILE, JSON.stringify(await context.cookies()));
}
