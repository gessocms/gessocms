import type { Page } from '../state/types';

export const fixturePage: Page = {
  id: 'page_home',
  name: 'Home',
  root: {
    id: 'root',
    kind: 'page',
    props: {},
    children: [
      {
        id: 'hero',
        kind: 'section',
        props: { padding: 64 },
        children: [
          { id: 'hero-title', kind: 'heading', props: { text: 'Make something quiet.', level: 1 }, children: [] },
          { id: 'hero-sub', kind: 'text', props: { text: 'A visual CMS for people who like their sites fast.' }, children: [] },
          { id: 'hero-cta', kind: 'button', props: { label: 'Get started', href: '/start' }, children: [] },
        ],
      },
      {
        id: 'footer',
        kind: 'section',
        props: { padding: 24 },
        children: [{ id: 'footer-text', kind: 'text', props: { text: 'Made with gesso.' }, children: [] }],
      },
    ],
  },
};

export const fixtureAbout: Page = {
  id: 'page_about',
  name: 'About us',
  root: {
    id: 'about-root',
    kind: 'page',
    props: {},
    children: [
      {
        id: 'about-hero',
        kind: 'section',
        props: {},
        children: [{ id: 'about-title', kind: 'heading', props: { text: 'About us', level: 1 }, children: [] }],
      },
    ],
  },
};

export const fixturePages: Page[] = [fixturePage, fixtureAbout];
