// Run (from e2e/, no backend needed; starts the editor's Vite dev server in mock mode):
//   npx e2e run --config e2e.editor.config.ts
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { showOn } from '../support/device.ts';

test('clicking a heading selects it on the canvas and in layers', async ({ app, screen, browser }) => {
  await app.open('/#design');
  const frame = browser.frameLocator('iframe[title="Page canvas"]');
  const heading = frame.getByRole('heading', 'Make something quiet.');
  await expect(heading).toBeVisible();

  await heading.tap();
  await expect(frame.getByRole('status')).toHaveText('heading');
  await expect(
    screen.getByRole('treeitem', 'heading · Make something quiet.', { selected: true }),
  ).toBeVisible();
});

test('selecting a layer highlights the node on the canvas', async ({ app, screen, browser }) => {
  await app.open('/#design');
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Make something quiet.')).toBeVisible();

  await screen.getByRole('treeitem', 'text · Made with gesso.').tap();
  await expect(screen.getByRole('treeitem', 'text · Made with gesso.', { selected: true })).toBeVisible();
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('status')).toHaveText('text');
});

test('dragging a layer reorders the tree', async ({ app, screen, browser }) => {
  await app.open('/#design');
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Make something quiet.')).toBeVisible();
  await expect(screen.getByRole('combobox', 'Add block')).toBeVisible();

  await browser.evaluate(() => {
    const src = document.querySelector('[data-layer-id="hero-cta"]');
    const dst = document.querySelector('[data-layer-id="hero-title"]');
    if (!(src instanceof HTMLElement) || !(dst instanceof HTMLElement)) throw new Error('missing layers');
    const a = src.getBoundingClientRect();
    const b = dst.getBoundingClientRect();
    const fire = (type, x, y) => {
      src.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          clientX: x,
          clientY: y,
          pointerId: 1,
          pointerType: 'mouse',
          buttons: type === 'pointerup' ? 0 : 1,
        }),
      );
    };
    const fx = a.left + 24;
    const fy = a.top + a.height / 2;
    const tx = b.left + 24;
    const ty = b.top + b.height * 0.8;
    fire('pointerdown', fx, fy);
    fire('pointermove', fx, fy + 6);
    fire('pointermove', tx, ty);
    fire('pointerup', tx, ty);
  });

  await expect
    .poll(() =>
      browser.evaluate(() => [...document.querySelectorAll('[data-layer-id]')].map((el) => el.getAttribute('data-layer-id'))),
    )
    .toEqual(['root', 'hero', 'hero-title', 'hero-cta', 'hero-sub', 'footer', 'footer-text']);
});

test('alt+arrow reorders a layer and keeps keyboard focus', async ({ app, screen, browser }) => {
  await app.open('/#design');
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Make something quiet.')).toBeVisible();

  const title = screen.getByRole('treeitem', 'heading · Make something quiet.');
  await title.tap();
  await title.press('Alt+ArrowDown');
  await expect
    .poll(() =>
      browser.evaluate(() => [...document.querySelectorAll('[data-layer-id]')].map((el) => el.getAttribute('data-layer-id'))),
    )
    .toEqual(['root', 'hero', 'hero-sub', 'hero-title', 'hero-cta', 'footer', 'footer-text']);

  await screen.getByRole('treeitem', 'heading · Make something quiet.', { selected: true }).press('ArrowDown');
  await expect
    .poll(() =>
      browser.evaluate(() => document.querySelector('[role="treeitem"][aria-selected="true"]')?.getAttribute('data-layer-id')),
    )
    .toBe('hero-cta');
});

test('arrow keys move layer selection', async ({ app, screen, browser }) => {
  await app.open('/#design');
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Make something quiet.')).toBeVisible();

  await screen.getByRole('treeitem', 'page').tap();
  await screen.getByRole('treeitem', 'page', { selected: true }).press('ArrowDown');
  await expect
    .poll(() =>
      browser.evaluate(() => document.querySelector('[role="treeitem"][aria-selected="true"]')?.getAttribute('data-layer-id')),
    )
    .toBe('hero');
});

test('device switch changes canvas width', async ({ app, screen, browser }) => {
  await app.open('/#design');
  await expect(browser.frameLocator('iframe[title="Page canvas"]').getByRole('heading', 'Make something quiet.')).toBeVisible();

  await showOn(screen, 'Phone (390px)');
  await expect
    .poll(() => browser.evaluate(() => getComputedStyle(document.querySelector('.canvas-frame')!).width))
    .toBe('390px');
});
