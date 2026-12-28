// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it, vi } from 'vitest';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import { fieldProblem, problemOf, useFieldErrors } from './fieldErrors';

const NO_ANSWER = messageOf(new TypeError());
const FAILED = messageOf(undefined);

it('never shows the words of the browser', () => {
  for (const cause of [
    new TypeError('Failed to fetch'), new TypeError('Load failed'), new TypeError('NetworkError when attempting to fetch resource.'),
  ]) expect(problemOf(cause)).toEqual({ field: '', message: NO_ANSWER });
  for (const cause of [
    new SyntaxError('Unexpected token < in JSON at position 0'), new DOMException('The operation was aborted.', 'AbortError'),
    new RangeError('Invalid array length'), new Error(), null, 'text',
  ]) expect(problemOf(cause)).toEqual({ field: '', message: FAILED });
});

it('keeps what the server and the editor say, and at which field', () => {
  expect(problemOf(new RequestError('This address is taken.', 409, 'taken', 'slug'))).toEqual({ field: 'slug', message: 'This address is taken.' });
  expect(problemOf(fieldProblem('name', 'Enter a name.'))).toEqual({ field: 'name', message: 'Enter a name.' });
  expect(problemOf({ field: 'name', message: 'required' }).message).toBe('Fill in this field.');
});

it('says beside the button that nobody answers', async () => {
  vi.stubGlobal('fetch', () => Promise.reject(new TypeError('Failed to fetch')));
  HTMLElement.prototype.scrollIntoView ??= () => {};
  function Form() {
    const errors = useFieldErrors();
    return <form><input {...errors.at('slug')} />{errors.rest()}<button type="button" onClick={() => void request('/pages/p').catch(errors.fail)}>Save</button></form>;
  }
  const host = document.body.appendChild(document.createElement('div'));
  await act(async () => render(<Form />, host));
  await act(async () => host.querySelector('button')!.click());
  await vi.waitFor(() => expect(host.querySelector('[role=alert]')?.textContent).toBe(NO_ANSWER));
  // It goes away once what it is about has reached the server, and only then.
  const arrived = (detail: string) => act(async () => void dispatchEvent(new CustomEvent('gesso:arrived', { detail })));
  await arrived('Something else');
  expect(host.querySelector('[role=alert]')).not.toBeNull();
  await arrived(NO_ANSWER);
  expect(host.querySelector('[role=alert]')).toBeNull();
  render(null, host);
  vi.unstubAllGlobals();
});
