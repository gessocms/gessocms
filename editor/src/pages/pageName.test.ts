import { expect, it } from 'vitest';
import { pageName } from './pageName';

it('tells pages with the same title apart by their address', () => {
  const pages = [
    { slug: '', title: 'Marsh Kitchen' },
    { slug: 'home-2', title: 'Marsh kitchen ' },
    { slug: 'about', title: 'About' },
    { slug: 'x', title: ' ' },
  ];
  expect(pages.map((page) => pageName(page, pages, (p) => p.title))).toEqual([
    'Marsh Kitchen · /', 'Marsh kitchen · /home-2', 'About', 'Untitled page',
  ]);
});
