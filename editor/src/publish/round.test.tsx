// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { useRound } from './round';

it('tells when the review or the plan of this draft moves on, and not for the first news', async () => {
  const moved = vi.fn();
  function Bar() {
    useRound('p', moved);
    return null;
  }
  const host = document.createElement('div');
  await act(() => render(<Bar />, host));
  const hear = (id: string, round: string) => dispatchEvent(new CustomEvent('gesso:draft', { detail: { id, round } }));
  hear('p', '1-in_review-');
  hear('p', '1-in_review-');
  hear('other', '9-approved-');
  expect(moved).toHaveBeenCalledTimes(0);
  hear('p', '2-changes_requested-');
  expect(moved).toHaveBeenCalledTimes(1);
  await act(() => render(null, host));
  hear('p', '3-in_review-');
  expect(moved).toHaveBeenCalledTimes(1);
});
