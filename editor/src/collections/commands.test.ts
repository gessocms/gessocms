import { expect, it } from 'vitest';
import { commands, matching, score } from './commands';
import type { Collection } from './model';

const collection = (id: string, name: string, singular_name: string, items = 2) =>
  ({ id, name, singular_name, slug: name.toLowerCase(), route: name.toLowerCase(), items, fields: [] }) as unknown as Collection;
const all = [collection('c1', 'Posts', 'Post'), collection('c2', 'Team', 'Person')];
const everything = () => true;

it('puts a new item of each collection one step away', () => {
  const found = matching(commands(all, everything), '');
  expect(found.map((c) => c.name)).toEqual(['New post', 'New person', 'New page']);
  expect(found[0].url).toMatch(/^\?collection=c1&new=/);
  expect(matching(commands(all, everything), 'new po')[0].name).toBe('New post');
  expect(matching(commands(all, everything), 'write post')[0].name).toBe('New post');
});

it('leads to the first post on a site that has none', () => {
  const shop = commands([], everything);
  for (const search of ['blog', 'news', 'post', 'posts', 'write']) expect(matching(shop, search).find(({ kind }) => kind === 'do'), search).toMatchObject({ name: 'Write news or posts', posts: true });
  expect(commands([], (permission) => permission !== 'manageSchema').some((c) => c.posts)).toBe(false);
  expect(commands(all, everything).some((c) => c.posts)).toBe(false);
});

it('offers only what somebody may do', () => {
  const reviewer = commands(all, (permission) => permission === 'comment' || permission === 'approve');
  expect(reviewer.some((c) => c.kind === 'do')).toBe(false);
  expect(reviewer.map((c) => c.name)).toContain('Posts');
  expect(reviewer.map((c) => c.name)).toContain('Home');
  expect(reviewer.map((c) => c.name)).not.toContain('Media');
  expect(reviewer.map((c) => c.name)).not.toContain('Fields of Posts');
  expect(reviewer.map((c) => c.name)).not.toContain('Team settings');
  expect(reviewer.filter((c) => c.name === 'People' && c.kind === 'screens')).toEqual([]);
});

it('finds names by the start of their words, without accents', () => {
  expect(score('cafe', 'Café Müller')).toBeGreaterThan(0);
  expect(score('mull ca', 'Café Müller')).toBeGreaterThan(0);
  expect(score('fé', 'Café Müller')).toBe(0);
  expect(score('posts', 'Posts')).toBeGreaterThan(score('posts', 'Posts of the week'));
  expect(matching(commands(all, everything), 'rss').map((c) => c.name)).toEqual(['Settings of Posts', 'Settings of Team']);
});

it('knows the words that people have for a screen', () => {
  const first = (search: string) => matching(commands(all, everything), search).map((c) => c.name);
  for (const part of ['Colors and fonts', 'Menu and footer', 'Shared parts', 'Layouts', 'Content types']) expect(first('design'), part).toContain(part);
  for (const [search, screen] of [
    ['menu', 'Menu and footer'], ['trash', 'Pages'], ['schedule', 'Calendar'], ['people', 'People'],
    ['phone', 'Shared parts'], ['opening hours', 'Shared parts'], ['opening hours', 'Site settings'], ['unpublish', 'Pages'], ['unpublish', 'Posts'], ['undo', 'Activity'],
    ['footer', 'Shared parts'], ['navigation', 'Menu and footer'], ['inbox', 'Home'], ['comments', 'Home'], ['forms', 'Messages'],
    ['fields', 'Content types'], ['collections', 'Content types'], ['templates', 'Layouts'], ['logo', 'Menu and footer'], ['theme', 'Colors and fonts'],
    ['dark mode', 'Colors and fonts'], ['night', 'Colors and fonts'], ['block style', 'Colors and fonts'],
    ['visitors', 'Statistics'], ['team', 'People'], ['colleague', 'People'], ['domain', 'Site settings'], ['language', 'Site settings'],
    ['password', 'Account'], ['two step', 'Account'], ['smtp', 'Mail'], ['contact form', 'Messages'],
    ['chatgpt', 'AI apps'], ['keys', 'AI apps'], ['share', 'Preview links'], ['guests', 'Preview links'],
  ]) expect(first(search!), search).toContain(screen);
});

it('shows AI apps to everybody, and all preview links to those with settings', () => {
  // Whoever works on a part of the site finds nothing that is about all of it.
  const part = commands([{ ...all[0]!, adds: false }, { ...all[1]!, mine: false }], (may) => may !== 'manageSettings', [{ kind: 'page' }]).map(({ id }) => id);
  expect(part).toContain('Pages');
  expect(part.filter((id) => ['Analytics', 'Navigation', 'Forms', 'AI apps', 'new-page', `new:${all[0]!.id}`, all[1]!.id].includes(id))).toEqual([]);
  const names = (may: (permission: string) => boolean) => commands(all, may as typeof everything).filter((c) => c.kind === 'screens').map((c) => c.name);
  expect(names(() => false)).toContain('AI apps');
  expect(names((permission) => permission !== 'manageSettings')).not.toContain('Preview links');
  expect(names(everything)).toContain('Preview links');
});
