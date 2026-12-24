// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it } from 'vitest';
import type { FormContext } from './FieldControl';
import { PublishedOn } from './PublishedOn';

const form = { problem: () => undefined, readOnly: false } as unknown as FormContext;
const text = (props: Partial<Parameters<typeof PublishedOn>[0]>) => {
  const host = document.createElement('div');
  act(() => render(<PublishedOn value={undefined} live={false} change={() => {}} form={form} {...props} />, host));
  return host.textContent!;
};

it('says which date an item keeps that was on the site before', () => {
  expect(text({})).toContain('The moment you publish');
  const again = text({ first: Date.UTC(2024, 6, 20, 12) });
  expect(again).toMatch(/2024.*Change.*keeps it when you publish it again/);
  expect(again).not.toContain('The moment you publish');
  expect(text({ first: Date.UTC(2024, 6, 20, 12), live: true })).not.toContain('again');
  // A date that somebody chose is said as it is.
  expect(text({ first: Date.UTC(2024, 6, 20, 12), value: '2019-05-04T09:30:00Z' })).toMatch(/2019.*Change$/);
});

it('says the day it is planned for, and opens the plan to change that', () => {
  const planned = text({ plan: { at: '2099-05-07T07:00:00Z', change() {} } });
  expect(planned).toMatch(/2099.*Change.*It is planned for then\./);
  expect(planned).not.toContain('The moment you publish');
  expect(text({ plan: { at: '2099-05-07T07:00:00Z' } })).not.toContain('Change');
  // The date it had before, or that somebody chose, stays its date.
  expect(text({ plan: { at: '2099-05-07T07:00:00Z', change() {} }, first: Date.UTC(2024, 6, 20, 12) })).toMatch(/2024/);
});
