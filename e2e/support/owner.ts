import { closeSync, existsSync, mkdirSync, openSync, readFileSync, statSync, unlinkSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { surfaceOf } from '@e2e-dev/web';
import { engine } from './engine.ts';

/** First-run and invite accounts use this password (15+ characters). */
export const E2E_PASSWORD = 'gesso-e2e-owner-15';

export const AUTHENTICATOR = {
  protocol: 'ctap2' as const,
  transport: 'internal' as const,
  hasResidentKey: true,
  hasUserVerification: true,
  isUserVerified: true,
  automaticPresenceSimulation: true,
};

const DIR = join(dirname(fileURLToPath(import.meta.url)), '..', '.e2e');
const COOKIE_FILE = join(DIR, 'owner-cookies.json');
const LOCK_FILE = join(DIR, 'owner.lock');

type Screen = {
  getByLabel: (name: string) => { fill: (value: string) => Promise<unknown> };
  getByRole: (role: string, name: string) => { tap: () => Promise<unknown> };
};

type Cookie = {
  name: string;
  value: string;
  domain?: string;
  path?: string;
  url?: string;
  expires?: number;
  httpOnly?: boolean;
  secure?: boolean;
  sameSite?: 'Strict' | 'Lax' | 'None';
};

async function withLock<T>(fn: () => Promise<T>): Promise<T> {
  mkdirSync(DIR, { recursive: true });
  const start = Date.now();
  for (;;) {
    try {
      closeSync(openSync(LOCK_FILE, 'wx'));
      break;
    } catch {
      if (Date.now() - start > 60_000) {
        throw new Error('timed out waiting for the owner lock');
      }
      try {
        if (Date.now() - statSync(LOCK_FILE).mtimeMs > 90_000) {
          unlinkSync(LOCK_FILE);
        }
      } catch {
        // Another spec stole or removed the lock.
      }
      await new Promise((r) => setTimeout(r, 50));
    }
  }
  try {
    return await fn();
  } finally {
    try {
      unlinkSync(LOCK_FILE);
    } catch {
      // Already released.
    }
  }
}

/** Create the first-run owner or reuse this run's session. Waits for signed-in chrome. */
export async function ensureOwner(
  app: { open: (path: string) => Promise<unknown> },
  screen: Screen,
  name: string,
): Promise<void> {
  await withLock(async () => {
    await app.open('/editor/');
    const live = surfaceOf(engine);
    if (!live) throw new Error('no live browser surface');
    const page = live.page();
    const context = live.context();
    const media = page.getByRole('button', { name: 'Media' });

    const signedIn = async (timeout: number) => {
      try {
        await media.waitFor({ state: 'visible', timeout });
        return true;
      } catch {
        return false;
      }
    };

    if (await signedIn(1_000)) {
      writeFileSync(COOKIE_FILE, JSON.stringify(await context.cookies()));
      return;
    }

    if (existsSync(COOKIE_FILE)) {
      try {
        const cookies = JSON.parse(readFileSync(COOKIE_FILE, 'utf8')) as Cookie[];
        await context.addCookies(cookies);
        await page.reload();
        if (await signedIn(8_000)) {
          return;
        }
      } catch {
        // Stale cookies; fall through to the UI.
      }
    }

    const status = (await page.evaluate(async () => {
      const res = await fetch('/api/auth/status');
      return res.json();
    })) as { setupRequired: boolean; user: unknown };

    if (!status.user) {
      const cdp = await context.newCDPSession(page);
      await cdp.send('WebAuthn.enable');
      await cdp.send('WebAuthn.addVirtualAuthenticator', { options: AUTHENTICATOR });

      if (status.setupRequired) {
        await screen.getByLabel('Your name').fill(name);
        await screen.getByLabel('New password').fill(E2E_PASSWORD);
        await screen.getByLabel('Confirm password').fill(E2E_PASSWORD);
        await screen.getByRole('button', 'Create account').tap();
        await screen.getByRole('button', 'I’ve saved my key').tap();
      } else {
        await screen.getByLabel('Your name').fill(name);
        await screen.getByLabel('Password').fill(E2E_PASSWORD);
        await screen.getByRole('button', 'Sign in').tap();
      }
    }

    if (!(await signedIn(30_000))) {
      throw new Error('signed-in editor chrome never appeared');
    }
    writeFileSync(COOKIE_FILE, JSON.stringify(await context.cookies()));
  });
}
