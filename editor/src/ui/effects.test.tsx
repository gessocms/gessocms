// @vitest-environment jsdom
import { render } from 'preact';
import { useEffect } from 'preact/hooks';
import { act } from 'preact/test-utils';
import { expect, it } from 'vitest';

const said: string[] = [];
function Listens() {
  useEffect(() => {
    said.push('listens');
    return () => void said.push('stopped');
  }, []);
  return null;
}

it('takes a component away', () => {
  const box = document.createElement('div');
  act(() => render(<Listens />, box));
  render(null, box);
  expect(said).toEqual(['listens']);
});

it('has cleaned up after it before the next test begins, and before the page is closed', () => {
  expect(said).toEqual(['listens', 'stopped']);
});
