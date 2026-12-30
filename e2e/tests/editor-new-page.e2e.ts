// Needs the editor embedded in the server: run `npm run build` in editor/ first
// (CI does), then `npx e2e run --config e2e.config.ts` from here.
//
// A fresh database has no pages. This creates one from the editor and publishes
// it with the top-bar Publish button.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { ensureWorkspace, openScreen, uniqueSlug } from '../support/workspace.ts';

test('create a new page and publish it from the top bar', async ({ app, screen, browser }) => {
  await ensureWorkspace(app, screen, 'Page Tester');
  const slug = uniqueSlug('about-layout-test');
  const collectionName = uniqueSlug('Editorial archive');

  await screen.getByRole('button', 'New page').tap();
  const dialog = screen.getByRole('dialog', 'New page');
  await expect(dialog).toBeVisible();
  await browser.locator('dialog[aria-label="New page"] .layout-options .article').click();
  await screen.getByLabel('Page title').fill('About');
  await screen.getByLabel('Page address').fill(slug);
  await browser.locator('dialog[aria-label="New page"] button[type="submit"]').click();
  await expect(dialog).toBeHidden();

  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · About')).toBeVisible();

  await screen.getByRole('button', 'Publish').tap();
  await expect(screen.getByRole('dialog', 'Put this page online')).toBeVisible();
  // The first line of the review, not the one below it for who looks and by when.
  await browser.locator('.editorial-review > summary').click();
  await browser.locator('.editorial-review textarea').fill('Check the introduction.');
  await screen.getByRole('button', 'Send for review').tap();
  await browser.locator('.editorial-review summary:text-is("Waiting for review")').waitFor();
  await expect(screen.getByRole('button', 'Approve')).toBeHidden();
  await expect(browser.locator('.panel-when')).toBeHidden();
  await screen.getByRole('button', 'Close').tap();
  await screen.getByRole('button', 'Back to Home').tap();
  await openScreen('Calendar');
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
  await screen.getByRole('button', 'Menu').tap();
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
  await screen.getByRole('button', 'Back to Home').tap();
  await browser.locator('.home-columns li:has-text("About") .state:has-text("Changes not published")').first().waitFor();
  await screen.getByRole('link', 'Pages').tap();
  await screen.getByLabel('Search pages').fill(slug);
  await browser.locator('.page-card:only-child').waitFor();
  await browser.locator('.page-card:has-text("About") .state.changed').waitFor();
  await screen.getByRole('button', 'More actions for About').tap();
  await screen.getByRole('button', 'Preview').tap();
  await screen.getByRole('button', 'Phone').tap();
  await browser.locator('.phone-preview iframe').waitFor();
  await screen.getByRole('button', 'Close').tap();
  await screen.getByRole('button', 'More actions for About').tap();
  await screen.getByRole('link', 'History').tap();
  await browser.locator('.event-row:has-text("published")').waitFor();

  await openScreen('Marketplace');
  await browser.locator('.catalog article:has(h2:text-is("Article")) button').click();
  const layoutDialog = screen.getByRole('dialog', 'New page');
  await expect(layoutDialog).toBeVisible();
  await browser.locator('dialog[aria-label="New page"] .layout-options .article input:checked').waitFor({ state: 'attached' });
  // A kind that most sites call the same brings its title along, until somebody writes another one.
  const chosen = browser.locator('dialog[aria-label="New page"] .layout-options .contact');
  await chosen.click();
  await expect(screen.getByLabel('Page title')).toHaveValue('Contact');
  await screen.getByLabel('Page title').fill('Find us');
  await browser.locator('dialog[aria-label="New page"] .layout-options .team').click();
  await expect(screen.getByLabel('Page title')).toHaveValue('Find us');
  await chosen.click();
  await screen.getByLabel('Page address').fill(uniqueSlug('find-us'));
  await browser.locator('dialog[aria-label="New page"] button[type="submit"]').click();
  await expect(layoutDialog).toBeHidden();
  await screen.getByRole('button', 'Build').tap();
  await expect(screen.getByRole('treeitem', 'heading · Find us')).toBeVisible();
  await expect(screen.getByRole('treeitem', 'heading · Opening hours')).toBeVisible();
  await screen.getByRole('button', 'Back to Home').tap();
  await openScreen('Marketplace');
  await screen.getByRole('button', 'Content types').tap();
  await browser.locator('.catalog article:has(h2:text-is("Posts")) button:text-is("Add")').click();
  await browser.locator('.name-form input').fill(collectionName);
  await screen.getByRole('button', 'Add it').tap();
  await browser.locator('.name-form [role=status]:has-text("was added")').waitFor();
  await browser.locator('.name-form [role=status] a').click();
  await browser.locator(`.collections h1:text-is("${collectionName}")`).waitFor();
  await browser.locator('.list-empty .g-button--primary').click();
  await browser.locator('.item-title textarea').fill('Review notes');
  await browser.locator('.save-state:has-text("Saved")').waitFor();
  await openScreen('Collections');
  await browser.locator(`.collections a:has-text("${collectionName}")`).first().click();
  await browser.locator('.grid-row a:text-is("Review notes")').waitFor();

  await openScreen('Navigation');
  await screen.getByRole('button', 'Add an entry').tap();
  await browser.locator('.rt-picker li button').first().click();
  await expect(browser.locator('.menu-links > li:last-child label input')).not.toHaveValue('');
  await browser.locator('.menu-links > li:last-child label input').fill('Home');
  await screen.getByRole('button', 'Publish changes').tap();
  await browser.locator('.ap-save:has-text("Visitors see it now")').waitFor();

  await openScreen('Forms');
  await screen.getByRole('button', 'New form').tap();
  await screen.getByLabel('Form name').fill('Enquiry');
  await screen.getByLabel('Question').fill('Message');
  await screen.getByRole('button', 'Create form').tap();
  await browser.locator('main :text("Enquiry")').first().waitFor();

  await openScreen('Plugins');
  // It is there already when this test runs a second time.
  await browser.locator('.ext-grid article:has-text("Reading time") button').first().waitFor();
  const install = browser.locator('.ext-grid article:has-text("Reading time") button:text-is("Install")');
  if (await install.count()) await install.click();
  await browser.locator('.ext-grid article:has-text("Reading time") button:text-is("Configure")').waitFor();
  await openScreen('Navigation');
  await browser.locator('.menu-links > li:first-child label input').waitFor();

  await openScreen('Analytics');
  await screen.getByRole('tab', 'Google').tap();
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
  await screen.getByRole('tab', 'Visitors').tap();
  await screen.getByRole('button', 'Count visits').tap();
  await browser.locator('.view-count:text-is("0")').waitFor();
  await browser.locator('summary:has-text("How visits are counted")').click();
  await browser.locator('pre:has-text("metrics.js")').waitFor();
  await screen.getByRole('tab', 'Speed').tap();
  await browser.locator('.traffic-rating').nth(2).waitFor();
});
