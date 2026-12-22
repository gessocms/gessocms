import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('the server answers with the gesso page', async ({ app, browser }) => {
  // `/` is the published site once another test has published a home page.
  await app.open('/editor/');
  await expect(browser).toHaveTitle('gesso.');
});
