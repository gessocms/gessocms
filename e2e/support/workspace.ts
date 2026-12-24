import { surfaceOf } from '@e2e-dev/web';
import type { Page } from 'playwright-core';
import { engine } from './engine.ts';
import { ensureOwner } from './owner.ts';

type Screen = {
  getByLabel: (name: string) => { fill: (value: string) => Promise<unknown> };
  getByRole: (role: string, name: string) => { tap: () => Promise<unknown> };
};

function page() {
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  return live.page();
}

export function uniqueSlug(prefix: string): string {
  return `${prefix}-${Date.now().toString(36)}${Math.floor(Math.random() * 1000)}`;
}

async function visible(locator: { waitFor: (opts: { state: 'visible'; timeout: number }) => Promise<unknown> }, timeout = 1_500) {
  try {
    await locator.waitFor({ state: 'visible', timeout });
    return true;
  } catch {
    return false;
  }
}

/** Sign in, create the first site when the form is still up, then open the dashboard. */
export async function ensureWorkspace(
  app: { open: (path: string) => Promise<unknown> },
  screen: Screen,
  name: string,
): Promise<void> {
  await ensureOwner(app, screen, name);
  const ui = page();
  const firstSite = ui.getByRole('heading', { name: 'Create your first site' });
  if (await visible(firstSite)) {
    await screen.getByLabel('Site name').fill('North Studio');
    await ui.locator('label.starter.north-studio').click();
    await screen.getByRole('button', 'Create site').tap();
    const home = ui.locator('.site-nav');
    const refused = ui.locator('form:has(.starters) [role="alert"]');
    await home.or(refused).first().waitFor();
    if (await refused.isVisible()) {
      // Another test made the site meanwhile. An emptied form asks nothing on leaving.
      await screen.getByLabel('Site name').fill('');
      await app.open('/editor/');
    }
  }
  if (await visible(ui.locator('.shell'), 1_000)) {
    await screen.getByRole('button', 'Dashboard').tap();
  }
  await ui.locator('.dashboard').waitFor();
  if (!(await visible(ui.locator('.site-nav'), 2_000))) {
    await ui.getByRole('button', { name: 'New page', exact: true }).click();
    await screen.getByLabel('Page title').fill('Workspace Home');
    await screen.getByLabel('Page slug').fill(uniqueSlug('workspace-home'));
    await ui.locator('dialog[aria-label="New page"] button[type="submit"]').click();
    await ui.getByRole('button', { name: 'Dashboard', exact: true }).waitFor();
    await screen.getByRole('button', 'Dashboard').tap();
    await ui.locator('.site-nav').waitFor();
  }
}

/** Opens a screen of the workspace by its name in addresses; see editor/src/pages/tabs.ts. */
export async function openScreen(tab: string, ui: Page = page()): Promise<void> {
  await ui.goto(new URL(`/editor/?tab=${encodeURIComponent(tab)}`, ui.url()).href);
  await ui.locator('main h1').first().waitFor();
}

export async function createPage(
  screen: Screen,
  title: string,
  slug: string,
): Promise<void> {
  const ui = page();
  if (await ui.locator('.shell').isVisible()) await screen.getByRole('button', 'Menu').tap();
  await ui.getByRole('button', { name: 'New page', exact: true }).click();
  await ui.getByRole('dialog', { name: 'New page' }).waitFor();
  await screen.getByLabel('Page title').fill(title);
  await screen.getByLabel('Page slug').fill(slug);
  await ui.locator('dialog[aria-label="New page"] button[type="submit"]').click();
  await ui.locator('.shell').waitFor();
}

export { page as workspacePage };
