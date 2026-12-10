import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('the server answers with the gesso page', async ({ app, browser }) => {
  await app.open('/');
  // The placeholder page and the built editor share this title.
  await expect(browser).toHaveTitle('gesso.');
});
