import { expect, it } from 'vitest';
import { inspectPage } from './Review';
import type { Snapshot } from './Metadata';
import type { Node } from '../state/types';

const doc: Snapshot = {
  revision: 'a',
  url: 'https://example.test/',
  title: 'Home',
  metadata: {
    title: '',
    description: 'A short introduction.',
    canonical: '',
    social_title: '',
    social_description: '',
    social_image: '',
    redirects: [],
    noindex: false,
  },
};
const heading: Node = { kind: 'heading', props: { level: 1, text: 'Welcome' }, id: 'h', children: [] };
const page: Node = { kind: 'page', id: 'home', props: {}, children: [heading] };

it('falls back to the page title while checking the live draft tree', () => {
  expect(inspectPage(page, doc).filter(([, warning]) => warning)).toEqual([]);
});

it('finds indexing, content, image and link issues in nested sections', () => {
  const root: Node = {
    ...page,
    children: [
      {
        kind: 'section',
        id: 's',
        props: {},
        children: [
          heading,
          { ...heading, id: 'h2' },
          { kind: 'image', id: 'i', props: { src: '/photo.png' }, children: [] },
          { kind: 'button', id: 'b', props: { href: '#', label: 'Go' }, children: [] },
        ],
      },
    ],
  };
  const checks = inspectPage(root, {
    ...doc,
    metadata: { ...doc.metadata, title: 'a'.repeat(61), description: ' ', noindex: true },
  });
  expect(checks.filter(([, warning]) => warning)).toHaveLength(6);
  expect(checks.flat().join(' ')).toContain('alt text');
});
