// Needs the editor embedded in the server: run `npm run build` in editor/ first.
import { surfaceOf, test } from '@e2e-dev/web';
import { expect } from 'e2e';
import { engine } from '../support/engine.ts';
import { ensureOwner } from '../support/owner.ts';

type Live = ReturnType<NonNullable<ReturnType<typeof surfaceOf>>['page']>;

function livePage(): Live {
  const live = surfaceOf(engine);
  if (!live) throw new Error('no live browser surface');
  return live.page();
}

const canvas = (page: Live) => page.frameLocator('iframe[title="Page canvas"]');
const button = (page: Live, name: string) => page.getByRole('button', { name, exact: true });

async function newPage(page: Live, title: string, slug: string) {
  await button(page, 'New page').click();
  await page.getByLabel('Page title').fill(title);
  await page.getByLabel('Page slug').fill(slug);
  await button(page, 'Create').click();
  await canvas(page).getByRole('heading', { name: title, exact: true }).waitFor();
}

test('the fields of a block look the same in Edit and Build', async ({ app, screen }) => {
  await ensureOwner(app, screen, 'Field Tester');
  const page = livePage();
  await newPage(page, 'Fields', 'fields-qa');
  await button(page, 'Build').click();
  await page.getByLabel('Add block').selectOption('button');
  const look = () =>
    page.locator('.d-sec').first().locator('.d-row :is(input, select, textarea)').evaluateAll((all) =>
      all.map((field) => {
        const { borderTopStyle, borderTopWidth, borderRadius, color } = getComputedStyle(field);
        return [borderTopStyle, borderTopWidth, borderRadius === '0px', color].join();
      }),
    );
  await page.getByLabel('Button URL').waitFor();
  const [wanted] = await look();
  expect(wanted.startsWith('solid,1px,false')).toBe(true);
  for (const [mode, label, kind] of [['Edit', 'Button URL', 'button'], ['Edit', 'Text', 'text'], ['Build', 'Text', 'text']]) {
    if (kind === 'text' && mode === 'Edit') {
      await button(page, 'Build').click();
      await page.getByLabel('Add block').selectOption('text');
    }
    await button(page, mode).click();
    await page.getByLabel(label, { exact: true }).first().waitFor();
    expect([...new Set(await look())]).toEqual([wanted]);
  }
});
