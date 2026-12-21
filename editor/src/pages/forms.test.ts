import { expect, it } from 'vitest';
import { csvUrl, fieldPayload, MAX_FIELDS, parseOptions } from './formsLogic';

it('caps forms at 30 fields and builds a CSV export path', () => {
  expect(MAX_FIELDS).toBe(30);
  expect(csvUrl('abc')).toBe('/api/editor/forms/abc/submissions.csv');
});

it('keeps select options and drops them for other kinds', () => {
  expect(parseOptions(' Red \n\nBlue\n')).toEqual(['Red', 'Blue']);
  expect(fieldPayload({ label: 'Color', kind: 'select', required: true, options: ['Red'] })).toEqual({
    label: 'Color', kind: 'select', required: true, options: ['Red'],
  });
  expect(fieldPayload({ label: 'Name', kind: 'text', required: true, options: ['x'] })).toEqual({
    label: 'Name', kind: 'text', required: true,
  });
});
