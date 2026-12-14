// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureOwner } from '../support/owner.ts';

test('sign out is on the top bar after login', async ({ app, screen }) => {
  await ensureOwner(app, screen, 'Sign Out Tester');
  await expect(screen.getByRole('button', 'Sign out')).toBeVisible();
});
