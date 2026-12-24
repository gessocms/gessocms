// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it } from 'vitest';
import type { Subject } from './subject';
import { tell, useOlder } from './went';

const Way = ({ id }: { id: string }) => <p>{useOlder(id) ? 'yes' : 'no'}</p>;

it('keeps the way back for the page that went online, also when the card is gone', async () => {
  const host = document.body.appendChild(document.createElement('div'));
  const says = async (id: string) => { await act(() => render(<Way id={id} />, host)); return host.textContent; };
  const subject = { kind: 'page', id: 'p', name: 'Prices' } as Subject;
  const done = { staticExport: 'ok', error: null, path: '/', url: null, version: 'v2', canPutBack: true } as const;
  await act(() => tell({ what: 'online', subject, done }));
  await act(() => tell(undefined));
  expect([await says('p'), await says('other')]).toEqual(['yes', 'no']);
  await act(() => tell({ what: 'back', subject, done }));
  expect(await says('p')).toBe('no');
  render(null, host);
});
