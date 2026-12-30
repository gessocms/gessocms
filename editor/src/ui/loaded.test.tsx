// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '../state';
import { LoadError, Within } from './loaded';

const host = document.createElement('div');
const said = vi.spyOn(console, 'error');
beforeEach(() => void said.mockReset());
afterEach(() => render(null, host));

/** Draws its title only from an answer that is whole. */
const Screen = ({ answer }: { answer: { title?: string } }) => <h1>{answer.title!.trim()}</h1>;
const show = (at: string, answer: object) => act(() => render(
  <main><nav>Menu</nav><Within at={at} instead={<LoadError retry={() => {}}>It did not open.</LoadError>}><Screen answer={answer} /></Within></main>, host));

it('says that a screen broke where the screen was, and draws the next one in the same place', async () => {
  await show('?tab=Pages', { title: 'Pages' });
  expect(host.innerHTML).toBe('<main><nav>Menu</nav><h1>Pages</h1></main>');
  await show('?tab=Pages', {});
  expect(host.querySelector('[role=alert]')!.textContent).toContain('It did not open.');
  expect(host.querySelector('nav')).not.toBeNull();
  expect(host.querySelector('h1')).toBeNull();
  expect(said).toHaveBeenCalledOnce();
  // It is not drawn again until somebody goes on.
  await show('?tab=Pages', { title: 'Pages' });
  expect(host.querySelector('h1')).toBeNull();
  await show('?tab=Media', { title: 'Media' });
  expect(host.innerHTML).toBe('<main><nav>Menu</nav><h1>Media</h1></main>');
  // Back at the first one it gets another try.
  await show('?tab=Pages', { title: 'Pages' });
  expect(host.innerHTML).toBe('<main><nav>Menu</nav><h1>Pages</h1></main>');
});
