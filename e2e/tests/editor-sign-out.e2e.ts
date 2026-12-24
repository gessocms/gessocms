// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace, openScreen } from '../support/workspace.ts';

test('sign out is on the screen of one’s account after login', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Sign Out Tester');
  await openScreen('Account');
  await expect(screen.getByRole('button', 'Sign out')).toBeVisible();
});
