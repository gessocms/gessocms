import { expect, it } from 'vitest';
import { pagePath } from './pagePath';

it('names the page of an address', () => {
  for (const [address, page] of [
    ['/', ''],
    ['/index.html', ''],
    ['/about', 'about'],
    ['/docs/setup/', 'docs/setup'],
    ['/docs/setup/index.html', 'docs/setup'],
    ['/photo.png', undefined],
    ['//', undefined],
    ['/Docs/', undefined],
  ] as const) {
    expect(pagePath(address)).toBe(page);
  }
});
