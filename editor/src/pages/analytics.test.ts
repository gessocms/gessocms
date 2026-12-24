import { expect, it } from 'vitest';
import { rateVital } from './Traffic';
import { buildChecks } from './Seo';
import { exportNote } from './exportNote';

it('rates raw p75 values at inclusive thresholds without treating missing data as zero', () => {
  for (const [key, good, needs] of [
    ['lcp', 2500, 4000],
    ['inp', 200, 500],
    ['cls', 0.1, 0.25],
  ] as const) {
    expect(rateVital(key, null)).toBe('empty');
    expect(rateVital(key, good)).toBe('good');
    expect(rateVital(key, good + 0.0001)).toBe('needs');
    expect(rateVital(key, needs)).toBe('needs');
    expect(rateVital(key, needs + 0.0001)).toBe('poor');
  }
});

it('checks other titles, the homepage, headings and missing image descriptions', () => {
  const home = { id: 'a', slug: '', title: 'Studio' };
  const other = { id: 'b', slug: 'about', title: ' studio ' };
  expect(
    buildChecks(home, [home, other], { headings: 2, missingAlt: 1 })
      .filter((c) => !c.passed)
      .map((c) => c.label),
  ).toEqual(['Unique title', 'Main heading', 'Picture descriptions']);
  expect(buildChecks(home, [home], { headings: 1, missingAlt: 0 }).every((c) => c.passed)).toBe(true);
});

it('does not call a site up to date when it could not be rebuilt', () => {
  expect(exportNote('ok')).toContain('up to date');
  for (const result of ['failed', 'busy', undefined]) expect(exportNote(result)).toContain('could not be rebuilt');
  expect(exportNote('no_site')).toContain('first page');
});
