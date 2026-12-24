// Sessions, a new browser, and sign-in with an identity provider. The provider
// is never required here: the other tests share this server and its owner.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { CLIENT, startProvider } from '../support/provider.ts';
import { ensureWorkspace } from '../support/workspace.ts';

const PASSWORD = 'e2e-owner-password';

test('a teammate comes in with the identity provider and an owner signs them out', async ({ app, screen }) => {
  await ensureWorkspace(app, screen, 'Access Tester');
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  const owner = live.page();
  const browser = live.context().browser();
  if (!browser) throw new Error('no second browser');
  const provider = await startProvider();
  const context = await browser.newContext();
  const click = (name: string) => owner.getByRole('button', { name, exact: true }).click();
  const rules = async () => {
    await click('Team');
    await click('Sessions and identity provider');
  };
  try {
    await rules();
    await click('Set up a provider');
    await owner.getByLabel('Name on the button').fill('Test ID');
    await owner.getByLabel('Issuer').fill('http://127.0.0.1:9');
    await owner.getByLabel('Client ID').fill(CLIENT.id);
    await owner.getByLabel('Client secret').fill(CLIENT.secret);
    await click('Save provider');
    await owner.getByText('Nothing answered at this address').waitFor();
    expect(await owner.getByLabel('Issuer').getAttribute('aria-invalid')).toBe('true');

    await owner.getByLabel('Issuer').fill(provider.issuer);
    await owner.getByLabel('Make an account for people who have none').check();
    await click('Add a group');
    await owner.getByLabel('Group', { exact: true }).fill('writers');
    await owner.getByLabel('Role', { exact: true }).selectOption('editor');
    await click('Save provider');

    // Until an owner came through, it cannot be required.
    await owner.getByText('Sign in with Test ID once as an owner first').waitFor();
    provider.person = { sub: 'owner', email: 'owner@gesso.test', name: 'Owner' };
    await owner.getByLabel('Current password').fill(PASSWORD);
    await click('Connect');
    await owner.getByText('You can sign in with Test ID from now on').waitFor();
    await click('Close');

    const member = await context.newPage();
    await member.goto(new URL('/editor/', owner.url()).href);
    const enter = member.getByRole('button', { name: 'Continue with Test ID' });
    provider.person = null;
    await enter.click();
    await member.getByText('Test ID didn’t sign you in').waitFor();
    provider.person = { sub: 'wren', email: 'wren@gesso.test', name: 'Wren', groups: ['writers'] };
    await enter.click();
    await member.getByRole('button', { name: 'Media', exact: true }).waitFor();

    await click('Team');
    expect(await owner.getByLabel('Role for Wren').inputValue()).toBe('editor');
    await click('Reset sign-in for Wren');
    await click('Sign out everywhere');
    await owner.getByText('1 session ended.').waitFor();
    await click('Cancel');
    await member.reload();
    await enter.waitFor();
  } finally {
    await context.close();
    // The other tests sign in without it.
    await owner.goto(new URL('/editor/', owner.url()).href);
    await rules();
    const remove = owner.locator('.access-policy').getByRole('button', { name: 'Remove', exact: true });
    await remove.click();
    await owner.getByRole('dialog').getByRole('button', { name: 'Remove', exact: true }).click();
    await owner.getByText('Provider removed.').waitFor();
    await provider.close();
  }
});
