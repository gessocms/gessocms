import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

test('the editor page loads and sends a Content-Security-Policy', async ({
  app,
  browser,
  request,
}) => {
  const res = await request.get('/editor/');
  expect(res.status).toBe(200);
  const csp = res.headers['content-security-policy'] ?? '';
  expect(csp).toContain("script-src 'self'");
  expect(csp).not.toContain('unsafe-inline');
  expect(res.headers['x-content-type-options']).toBe('nosniff');

  await app.open('/editor/');
  await expect(browser.locator('body')).toContainText('gesso');
});
