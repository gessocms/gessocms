import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import type { Page } from 'playwright-core';
import type { AxeResults, ElementContext, RunOptions } from 'axe-core';
import { checkScreen, type Problem } from './screen-check.ts';

const source = readFileSync(createRequire(import.meta.url).resolve('axe-core/axe.min.js'), 'utf8');
const RULES = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'];

type Axe = { axe: { run(context: ElementContext, options: RunOptions): Promise<AxeResults> } };

/** Everything that our own check and axe find on what is open now. With a dialog open only the dialog counts. */
export async function inspect(page: Page, options: { headings: boolean }): Promise<Problem[]> {
  // As a string it is no script of the page, so the policy of the server stays as it is.
  await page.evaluate(`window.axe || (() => { ${source} })()`);
  const found = await page.evaluate(async (rules) => {
    const dialog = [...document.querySelectorAll('dialog[open]')].filter((one) => one.matches(':modal')).at(-1);
    // The pages of the site stand in frames of their own.
    const { violations } = await (globalThis as unknown as Axe).axe.run(dialog ?? document, { runOnly: rules, iframes: false });
    return violations.flatMap(({ id, nodes }) => nodes.map((node) => `${id}: ${node.target.join(' ')} ${node.html.slice(0, 120)}`));
  }, RULES);
  return [...(await page.evaluate(checkScreen, options)), ...found];
}
