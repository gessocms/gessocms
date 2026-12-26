// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it } from 'vitest';
import '../state';
import { AddressField, followsTitle, placeOfItem } from './AddressField';

const host = document.body.appendChild(document.createElement('div'));
afterEach(() => render(null, host));

it('puts the folder of a language before the folder of the list, as the site does', async () => {
  expect(placeOfItem('blog', 'hello')).toEqual({ before: '/blog/', own: 'hello' });
  expect(placeOfItem('blog', 'pt-br/ola')).toEqual({ before: '/pt-br/blog/', own: 'ola' });
  expect(followsTitle('pt-br/ola-mundo', 'Olá mundo')).toBe(true);
  await act(() => render(<AddressField collection="c" item="i" route="blog" slug="pt-br/ola" before={false} set={() => {}} disabled={false} follow={false} />, host));
  expect(host.querySelector('.address-input span')!.textContent).toBe('/pt-br/blog/');
  expect(host.querySelector('input')!.value).toBe('ola');
});
