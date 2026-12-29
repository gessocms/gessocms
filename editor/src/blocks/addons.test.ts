// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { blockLabel } from '../canvas/kinds';
import { forgetAddonBlocks, loadAddonBlocks, loadChoices } from './addons';

it('gives the blocks of add-ons their own names everywhere, once they are known', async () => {
  const node = { kind: 'addon', props: { block: 'gesso-locations/hours' } } as unknown as Parameters<typeof blockLabel>[0];
  expect(blockLabel(node)).toBe('block from an add-on');
  vi.stubGlobal('fetch', async () => Response.json({ blocks: [{ block: 'gesso-locations/hours', name: 'Opening hours of the location' }] }));
  await loadAddonBlocks('another site');
  await vi.waitFor(() => expect(blockLabel(node)).toBe('Opening hours of the location'));
  vi.unstubAllGlobals();
});

it('offers what an owner let in from other services, ready to be placed', async () => {
  forgetAddonBlocks();
  vi.stubGlobal('fetch', async () => Response.json({ blocks: [], outside: [{ id: '01J8Z3K4M5N6P7Q8R9S0T1V2W3', name: 'Newsletter' }] }));
  const [one, ...more] = await loadChoices('one more site');
  expect(more).toEqual([]);
  expect(one).toMatchObject({ kind: 'embed', name: 'Newsletter', start: { props: { href: 'code:01J8Z3K4M5N6P7Q8R9S0T1V2W3', text: 'Newsletter' } } });
  vi.unstubAllGlobals();
});

it('calls a code from another service what its owner called it, and never a map', () => {
  const code = (text?: string) => ({ kind: 'embed', props: { href: 'code:01J00000000000000000000NEW', text } }) as unknown as Parameters<typeof blockLabel>[0];
  expect(blockLabel(code('Newsletter'))).toBe('Newsletter');
  expect(blockLabel(code())).toBe('From another service');
  expect(blockLabel({ kind: 'embed', props: {} } as unknown as Parameters<typeof blockLabel>[0])).toBe('map or video');
});
