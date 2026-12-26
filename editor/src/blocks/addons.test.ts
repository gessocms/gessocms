// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { blockLabel } from '../canvas/kinds';
import { loadAddonBlocks } from './addons';

it('gives the blocks of add-ons their own names everywhere, once they are known', async () => {
  const node = { kind: 'addon', props: { block: 'gesso-locations/hours' } } as unknown as Parameters<typeof blockLabel>[0];
  expect(blockLabel(node)).toBe('block from an add-on');
  vi.stubGlobal('fetch', async () => Response.json({ blocks: [{ block: 'gesso-locations/hours', name: 'Opening hours of the location' }] }));
  await loadAddonBlocks('another site');
  await vi.waitFor(() => expect(blockLabel(node)).toBe('Opening hours of the location'));
  vi.unstubAllGlobals();
});
