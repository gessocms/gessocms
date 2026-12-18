// Desktop and phone: the workspace must not overflow, and navigation must still open.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace, workspacePage } from '../support/workspace.ts';

async function overflows() {
  return workspacePage().evaluate(
    () => document.documentElement.scrollWidth > document.documentElement.clientWidth + 1,
  );
}

test('workspace navigation stays usable at 1280px and 375px without horizontal overflow', async ({
  app,
  screen,
  browser,
}) => {
  await ensureWorkspace(app, screen, 'Responsive Tester');
  const ui = workspacePage();
  await ui.setViewportSize({ width: 1280, height: 800 });
  await expect(browser.locator('.dashboard')).toBeVisible();
  expect(await overflows()).toBe(false);
  await expect(screen.getByRole('navigation', 'Workspace')).toBeVisible();
  await screen.getByRole('button', 'Pages').tap();

  await ui.setViewportSize({ width: 375, height: 812 });
  await expect(screen.getByRole('button', 'Workspace')).toBeVisible();
  expect(await overflows()).toBe(false);
  await screen.getByRole('button', 'Workspace').tap();
  await expect(screen.getByRole('navigation', 'Workspace')).toBeVisible();
  await screen.getByRole('button', 'Forms').tap();
  await expect(browser.locator('h1:text-is("Forms")')).toBeVisible();
  expect(await overflows()).toBe(false);
});
