import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('the server answers with the gesso placeholder', async ({ app, browser }) => {
  await app.open('/');
  await expect(browser.locator('body')).toContainText('gesso');
});
