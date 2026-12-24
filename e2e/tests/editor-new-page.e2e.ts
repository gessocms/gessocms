// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// A fresh database has no pages. This creates one from the editor and publishes
// it with the top-bar Publish button.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace, uniqueSlug } from '../support/workspace.ts';

test('create a new page and publish it from the top bar', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Page Tester');
  const slug = uniqueSlug('about-layout-test');
  const collectionName = uniqueSlug('Editorial archive');

  await browser.locator('button[aria-label="New page"]').click();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await browser.locator('dialog[aria-label="New page"] .layout-options .article').click();
  await screen.getByLabel('Page title').fill('About');
  await screen.getByLabel('Page slug').fill(slug);
  await browser.locator('dialog[aria-label="New page"] button[type="submit"]').click();
  await expect(dialog).toBeHidden();

  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · About')).toBeVisible();

  await screen.getByRole('button', 'Publish').tap();
  await expect(screen.getByRole('dialog', 'Put this page online')).toBeVisible();
  await browser.locator('.editorial-review summary').click();
  await browser.locator('.editorial-review textarea').fill('Check the introduction.');
  await screen.getByRole('button', 'Send for review').tap();
  await browser.locator('.editorial-review summary:text-is("Waiting for review")').waitFor();
  await expect(screen.getByRole('button', 'Approve')).toBeHidden();
  await expect(browser.locator('.panel-when')).toBeHidden();
  await screen.getByRole('button', 'Close').tap();
  await screen.getByRole('button', 'Dashboard').tap();
  await screen.getByRole('button', 'Calendar').tap();
  await browser.locator('.publishing-calendar h1:text-is("Calendar")').waitFor();
  await screen.getByRole('button', 'Next month').tap();
  await screen.getByRole('button', 'Today').tap();
  await browser.locator('.publishing-calendar a[href*="review=1"]:text-is("About")').click();
  await browser.locator('.editorial-review blockquote:text-is("Check the introduction.")').waitFor();
  await screen.getByRole('button', 'Publish without a review').tap();
  await screen.getByRole('button', 'Yes, do that').tap();
  await screen.getByLabel('On a day you choose').tap();
  await browser.locator('.panel-when input[type="datetime-local"]').fill('2099-06-15T14:30');
  // Other tests may have left drafts that the menu leads to. This one is about a single page.
  const others = browser.locator('.publish-panel .named-drafts button:text-is("Leave all out")');
  if (await others.count()) await others.click();
  await browser.locator('.panel-foot button:text-is("Schedule")').click();
  await browser.locator('.live-card:has-text("It goes online")').waitFor();
  await browser.locator('.edit-status:has-text("Scheduled: ")').waitFor();
  await screen.getByRole('button', 'Publish').tap();
  await browser.locator('.panel-when p:has-text("It is planned for")').waitFor();
  await screen.getByRole('button', 'Take it off the schedule').tap();
  await browser.locator('.panel-when p:has-text("It is planned for")').waitFor({ state: 'detached' });
  await screen.getByRole('button', 'Not yet').tap();
  await screen.getByRole('button', 'Google and sharing').tap();
  await screen.getByLabel('Short description').fill('Our design studio and its work.');
  await screen.getByRole('button', 'Save').tap();
  await browser.locator('dialog :text("Saved in the draft.")').first().waitFor();
  await screen.getByRole('button', 'Close dialog').tap();
  await screen.getByRole('button', 'Publish').tap();
  await browser.locator('.publish-panel .panel-foot .g-button--primary').click();
  await browser.locator('.live-card:has-text("Published.")').waitFor();
  await screen.getByRole('button', 'Menu').tap();
  await expect(screen.getByRole('button', 'Unpublish')).toBeVisible();
  await screen.getByRole('button', 'Menu').tap();
  await browser.locator('.edit-status :text-is("Live")').waitFor();
  await screen.getByRole('button', 'Build').tap();
  await screen.getByRole('treeitem', 'heading · About').tap();
  const text = browser.locator('textarea[aria-label="Text"]');
  await text.fill('Updated heading');
  await text.press('Tab');
  await browser.locator('.edit-status:has-text("Changes not published")').waitFor();
  await screen.getByRole('button', 'Dashboard').tap();
  await browser.locator('.overview-event:has-text("About")').first().waitFor();
  await browser.locator('.site-overview .status-total:has-text("Changes not published")').waitFor();
  await screen.getByLabel('Ask Gesso').fill('Review this page');
  await screen.getByRole('button', 'Continue').tap();
  await expect(screen.getByRole('dialog', 'Choose a page')).toBeVisible();
  await browser.locator('dialog[open] button').first().press('Escape');
  await expect(screen.getByRole('dialog', 'Choose a page')).toBeHidden();
  // A typed request would be lost with the next screen, which asks first.
  await screen.getByLabel('Ask Gesso').fill('');
  await screen.getByRole('button', 'Drafts').tap();
  await screen.getByRole('button', 'Recent').tap();
  await screen.getByRole('button', 'Pages').tap();
  await screen.getByLabel('Search pages').fill(slug);
  await browser.locator('.page-card:only-child').waitFor();
  await browser.locator('.page-card:has-text("About") .state.changed').waitFor();
  await screen.getByRole('button', 'Preview').tap();
  await screen.getByRole('button', 'Phone').tap();
  await browser.locator('.phone-preview iframe').waitFor();
  await screen.getByRole('button', 'Close').tap();
  await screen.getByRole('button', 'History').tap();
  await browser.locator('.event-row:has-text("published")').waitFor();

  await screen.getByRole('button', 'Marketplace').tap();
  await browser.locator('.catalog article:has(h2:text-is("Article")) button').click();
  const layoutDialog = screen.getByRole('dialog', 'New page');
  await expect(layoutDialog).toBeVisible();
  await browser.locator('dialog[aria-label="New page"] .layout-options .article input:checked').waitFor({ state: 'attached' });
  await screen.getByRole('button', 'Close new page').tap();
  await expect(layoutDialog).toBeHidden();
  await screen.getByRole('button', 'Collection kits').tap();
  await browser.locator('.catalog article:has(h2:text-is("Posts")) button:text-is("Set up kit")').click();
  await screen.getByLabel('Collection name').fill(collectionName);
  await screen.getByRole('button', 'Install kit').tap();
  await browser.locator('.name-form [role=status]:has-text("installed")').waitFor();
  await browser.locator('.name-form [role=status] a').click();
  await browser.locator(`.collections h1:text-is("${collectionName}")`).waitFor();
  await browser.locator('.list-empty .g-button--primary').click();
  await browser.locator('.item-title textarea').fill('Review notes');
  await browser.locator('.save-state:has-text("Saved")').waitFor();
  await screen.getByRole('button', 'Collections').tap();
  await browser.locator(`.collections a:has-text("${collectionName}")`).first().click();
  await browser.locator('.grid-row a:text-is("Review notes")').waitFor();

  await screen.getByRole('button', 'Navigation').tap();
  await screen.getByRole('button', 'Add an entry').tap();
  await browser.locator('.rt-picker li button').first().click();
  await expect(browser.locator('input[aria-label="Link label"]').last()).not.toHaveValue('');
  await browser.locator('input[aria-label="Link label"]').last().fill('Home');
  await screen.getByRole('button', 'Publish changes').tap();
  await browser.locator('.ap-save:has-text("Visitors see it now")').waitFor();

  await screen.getByRole('button', 'Forms').tap();
  await screen.getByRole('button', 'New form').tap();
  await screen.getByLabel('Form name').fill('Enquiry');
  await screen.getByLabel('Label').fill('Message');
  await screen.getByRole('button', 'Create form').tap();
  await browser.locator('main :text("Enquiry")').first().waitFor();

  await screen.getByRole('button', 'Plugins').tap();
  await browser.locator('.ext-grid article:has-text("Reading time") button:text-is("Install")').click();
  await browser.locator('.ext-grid article:has-text("Reading time") button:text-is("Configure")').waitFor();
  await screen.getByRole('button', 'Navigation').tap();
  await browser.locator('input[aria-label="Link label"]').first().waitFor();

  await screen.getByRole('button', 'Analytics').tap();
  await screen.getByRole('button', 'SEO').tap();
  await browser.locator('.seo-page option:has-text("About")').first().waitFor({ state: 'attached' });
  const about = await browser.locator('.seo-toolbar option:has-text("About")').first().getAttribute('value');
  await browser.locator('.seo-toolbar select').selectOption({ value: about! });
  await screen.getByLabel('Name in search results').fill('Studio search title');
  await screen.getByLabel('Name when shared').fill('Studio social title');
  await screen.getByLabel('Addresses that lead here').fill('studio-archive');
  await browser.locator('.seo-search-title:text-is("Studio search title")').waitFor();
  await browser.locator('.seo-social-copy strong:text-is("Studio social title")').waitFor();
  await screen.getByRole('button', 'Save').tap();
  await browser.locator('.seo-metadata :text("Saved in the draft.")').first().waitFor();
  await browser.locator('.seo-page option:has-text("Studio search title")').waitFor({ state: 'attached' });
  await screen.getByRole('button', 'Traffic & vitals').tap();
  await screen.getByRole('button', 'Enable measurements').tap();
  await browser.locator('.view-count:text-is("0")').waitFor();
  await browser.locator('summary:has-text("Measurement settings")').click();
  await browser.locator('pre:has-text("metrics.js")').waitFor();
});
