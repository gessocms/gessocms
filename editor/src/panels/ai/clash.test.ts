import { expect, it } from 'vitest';
import { fixturePage } from '../../api/fixtures';
import { clashOf, rowOf } from './clash';

const base = { node: 'hero-title', field: 'text', gone: false, old: 'Hello', suggested: '<p>Better</p>', current: 'Typed by a person' };

it('shows all three texts of a value that somebody changed', () => {
  expect(rowOf(base, fixturePage.root)).toEqual({
    what: 'Heading text', before: 'Hello', suggested: 'Better', now: 'Typed by a person',
  });
});

it('says when a block is gone, was to be removed or was moved', () => {
  expect(rowOf({ ...base, node: 'nowhere', gone: true, current: null }, fixturePage.root).now).toBe('Not on the page any more');
  expect(rowOf({ ...base, field: 'block', suggested: null }, fixturePage.root).suggested).toBe('Removed');
  const moved = rowOf({ ...base, field: 'block', suggested: 'Hello', current: null }, fixturePage.root);
  expect([moved.suggested, moved.now]).toEqual(['Moved', 'Moved']);
});

it('takes only an answer with differences for one', () => {
  expect(clashOf({ message: 'x', revision: 3 })).toBeUndefined();
  expect(clashOf({ message: 'x', revision: 3, differences: [base] })?.revision).toBe(3);
});
