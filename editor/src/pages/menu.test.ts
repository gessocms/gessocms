import { describe, expect, it } from 'vitest';
import type { Collection, SubField } from '../collections/model';
import type { Permission } from '../state/role';
import { DESIGN, entries, entryOf, officeTabs, partOf, SETTINGS, sortOut, tabsOf } from './menu';
import { SETTINGS_TABS, SITE_TABS } from './settingsTabs';

const refers = (...to: string[]) => to.map((collection, at) => ({ key: 'r' + at, name: collection, type: 'ref', options: { collection } })) as unknown as SubField[];
const kind = (slug: string, route: string | null, fields: SubField[] = []) =>
  ({ id: slug, slug, name: slug[0].toUpperCase() + slug.slice(1), singular_name: '', route, fields }) as unknown as Collection;

/** The permissions of gesso-core/src/roles.rs. */
const ALL: Permission[] = ['edit', 'comment', 'publish', 'approve', 'manageSchema', 'manageAppearance', 'delete', 'purge', 'manageTeam', 'manageSettings', 'bypassApproval', 'messages', 'design'];
const EDITOR: Permission[] = ['edit', 'comment', 'publish', 'approve', 'delete'];
const ROLES: Record<string, Permission[]> = {
  owner: ALL,
  designer: [...EDITOR, 'manageSchema', 'manageAppearance', 'design'],
  editor: EDITOR,
  /** An editor whom an owner lets read the messages. */
  reader: [...EDITOR, 'messages'],
  contributor: ['edit', 'comment'],
  reviewer: ['comment', 'approve'],
  viewer: [],
};
const blog = [kind('posts', 'blog', refers('authors', 'tags')), kind('authors', 'authors'), kind('tags', 'tags')];
const names = (role: string, all = blog, forms = true) =>
  entries(sortOut(all), (permission) => ROLES[role].includes(permission), forms).map(({ label }) => label);

describe('the menu', () => {
  it('has for each role what that role can do', () => {
    expect(names('owner')).toEqual(['Home', 'Posts', 'Pages', 'Media', 'Messages', 'Design', 'Settings']);
    expect(names('designer')).toEqual(['Home', 'Posts', 'Pages', 'Media', 'Design']);
    expect(names('editor')).toEqual(['Home', 'Posts', 'Pages', 'Media', 'Menu']);
    expect(names('reader')).toEqual(['Home', 'Posts', 'Pages', 'Media', 'Messages', 'Menu']);
    expect(names('contributor')).toEqual(['Home', 'Posts', 'Pages', 'Media']);
    expect(names('reviewer')).toEqual(['Home', 'Posts', 'Pages']);
    expect(names('viewer')).toEqual(['Home', 'Posts', 'Pages']);
    // The account of the person comes on top of these.
    expect(names('owner').length + 1).toBeLessThanOrEqual(8);
    expect(names('contributor').length + 1).toBeLessThanOrEqual(5);
  });

  it('shows messages once there is a form', () => {
    expect(names('owner', blog, false)).not.toContain('Messages');
  });

  it('leaves out what is about the whole site for whoever works on a part of it', () => {
    const part = (may: Permission[]) => entries(sortOut(blog), (one) => may.includes(one), true, false).map(({ label }) => label);
    expect(part(EDITOR)).toEqual(['Home', 'Posts', 'Pages', 'Media']);
    expect(part([...EDITOR, 'design'])).toEqual(['Home', 'Posts', 'Pages', 'Media']);
  });

  it('leads to the team and to messages for a role with nothing more', () => {
    const own = (may: Permission[]) => entries(sortOut(blog), (one) => may.includes(one), true).map(({ label }) => label);
    expect(own(['manageTeam'])).toEqual(['Home', 'Posts', 'Pages', 'People']);
    expect(own(['messages'])).toEqual(['Home', 'Posts', 'Pages', 'Messages']);
  });

  it('puts posts and recipes before the authors that both of them name, also after a move from another system', () => {
    const moved = [kind('authors', 'authors'), kind('categories', 'categories'), kind('posts', 'blog', refers('authors', 'categories')), kind('recipes', 'recipes', refers('authors', 'categories'))];
    expect(sortOut(moved).main.map(({ id }) => id)).toEqual(['posts', 'recipes', 'authors', 'categories']);
    expect(entryOf('?tab=Calendar', entries(sortOut(moved), () => true, false), sortOut(moved))).toBe('posts');
  });

  it('keeps five kinds of content and puts the rest under one entry', () => {
    const many = Array.from({ length: 7 }, (_, at) => kind('kind' + at, 'k' + at));
    expect(names('contributor', many)).toEqual(['Home', 'Kind0', 'Kind1', 'Kind2', 'Kind3', 'Kind4', 'More content', 'Pages', 'Media']);
    // One entry for a single kind would be as long, and hide its name.
    expect(names('contributor', many.slice(0, 6))).toEqual(['Home', 'Kind0', 'Kind1', 'Kind2', 'Kind3', 'Kind4', 'Kind5', 'Pages', 'Media']);
  });

  it('names a kind without pages of its own, after those that have some', () => {
    expect(names('contributor', [kind('prices', null), ...blog])).toEqual(['Home', 'Posts', 'Prices', 'Pages', 'Media']);
    const many = Array.from({ length: 7 }, (_, at) => kind('kind' + at, at ? 'k' + at : null));
    expect(sortOut(many).more.map(({ id }) => id)).toEqual(['kind0', 'kind6']);
  });
});

describe('what belongs to what', () => {
  it('makes a tab of what only one other kind uses', () => {
    const sorted = sortOut(blog);
    expect(sorted.main.map(({ id }) => id)).toEqual(['posts']);
    expect(tabsOf(sorted, 'tags').map(({ label }) => label)).toEqual(['Posts', 'Calendar', 'Authors', 'Tags']);
    // Two kinds use the authors: then they are nobody's.
    const shared = sortOut([...blog, kind('events', 'events', refers('authors'))]);
    expect(shared.main.map(({ id }) => id)).toEqual(['posts', 'events', 'authors']);
  });

  it('finds what refers from inside a list of groups, and follows it upwards', () => {
    const inside = [{ key: 'rows', name: 'Rows', type: 'repeater', options: { fields: refers('people') } }] as unknown as SubField[];
    const sorted = sortOut([kind('projects', 'work', inside), kind('people', 'people', refers('jobs')), kind('jobs', 'jobs')]);
    expect(sorted.main.map(({ id }) => id)).toEqual(['projects']);
    expect(sorted.under.get('projects')?.map(({ id }) => id)).toEqual(['people', 'jobs']);
  });

  it('loses nothing when kinds refer to themselves or to each other', () => {
    const own = sortOut([kind('pages', 'p', refers('pages'))]);
    expect(own.main.map(({ id }) => id)).toEqual(['pages']);
    const circle = sortOut([kind('a', 'a', refers('b')), kind('b', 'b', refers('a')), kind('c', 'c', refers('c'))]);
    expect(circle.main.map(({ id }) => id)).toEqual(['a', 'c']);
    expect(circle.under.get('a')?.map(({ id }) => id)).toEqual(['b']);
  });
});

describe('head office', () => {
  const chain = [{ ...kind('locations', 'locations'), chain: 'locations' }, { ...kind('services', 'services'), chain: 'services' }] as Collection[];
  const office = { side: 'office' as const, requests: 3, content: 1 };
  const home = { side: 'home' as const, requests: 0, content: 0 };
  const may = (role: string) => (permission: Permission) => ROLES[role].includes(permission);
  const menu = (all: Collection[], brand?: Parameters<typeof entries>[4], role = 'owner') => entries(sortOut(all), may(role), false, true, brand);
  const labels = (all: { label: string }[]) => all.map(({ label }) => label);

  it('has one entry for all locations, with a page here or a website of their own', () => {
    expect(labels(menu([]))).not.toContain('Locations');
    expect(labels(menu(chain))).toEqual(['Home', 'Locations', 'Pages', 'Media', 'Design', 'Settings']);
    expect(labels(menu([], office))).toEqual(['Home', 'Pages', 'Media', 'Locations', 'Design', 'Settings']);
    const both = menu(chain, office);
    expect(labels(both)).toEqual(labels(menu(chain)));
    expect(both.find(({ label }) => label === 'Locations')).toMatchObject({ url: '?tab=Locations', count: 3 });
  });

  it('is where a location sees what comes from there, also when it has locations itself', () => {
    expect(labels(menu(chain, home))).toEqual(['Home', 'Locations', 'Pages', 'Media', 'Head office', 'Design', 'Settings']);
    expect(labels(menu([], home, 'contributor'))).not.toContain('Head office');
    const shown = menu([], home);
    expect(entryOf('?tab=Head%20office', shown, sortOut([]))).toBe('Head office');
    expect(entryOf('?tab=Locations', shown, sortOut([]))).toBe('Head office');
    expect(entryOf('?tab=Locations', menu([], office), sortOut([]))).toBe('Locations');
    expect(entryOf('?tab=Locations', menu([]), sortOut([]))).toBe('settings');
  });

  it('has the same parts for both, each once', () => {
    const parts = ['Changed for many', 'Who offers what', 'Added by locations'];
    expect(labels(tabsOf(sortOut(chain), 'locations', may('editor'), office))).toEqual(['Locations', ...parts, 'Services']);
    expect(labels(officeTabs(false, office))).toEqual(['Changed for many', 'Who offers what (2)', 'Added by locations (1)', 'Shared']);
    expect(labels(tabsOf(sortOut(chain), 'locations', may('owner'), office))).toEqual(['Locations', ...labels(officeTabs(true, office)), 'Services']);
    expect(officeTabs(false, home)).toEqual([]);
    // Whoever only writes asks for such a change.
    expect(labels(tabsOf(sortOut(chain), 'locations', may('contributor'), office))).toEqual(['Locations', ...parts.slice(0, 2), 'Services']);
    expect(labels(tabsOf(sortOut(chain), 'locations', may('reviewer'), office))).toEqual(['Locations', 'Services']);
  });
});

describe('where an address belongs', () => {
  const sorted = sortOut([...blog, kind('prices', null)]);
  const shown = entries(sorted, () => true, true);
  const at = (search: string, open?: string) => entryOf(search, shown, sorted, open);

  it('marks the entry of every screen', () => {
    expect(at('')).toBe('Overview');
    expect(at('?tab=Analytics')).toBe('Overview');
    expect(at('?tab=Languages&lang=pt')).toBe('Pages');
    expect(at('?request=1')).toBe('Overview');
    expect(at('?collection=tags')).toBe('posts');
    expect(at('?collection=prices')).toBe('prices');
    expect(at('?item=1', 'authors')).toBe('posts');
    expect(at('?tab=Calendar')).toBe('posts');
    for (const { id } of DESIGN) expect(at('?tab=' + id)).toBe('design');
    for (const tab of [...Object.keys(SETTINGS_TABS), 'Team', 'Marketplace', 'Plugins', 'Integrations', 'AI apps', 'AI settings', 'Import', 'Activity']) expect(at('?tab=' + tab)).toBe('settings');
  });

  it('leads those without settings to their own AI apps and AI key from their account', () => {
    const few = entries(sorted, (permission) => ROLES.contributor.includes(permission), true);
    for (const tab of ['AI%20apps', 'AI%20settings', 'API%20keys']) expect(entryOf('?tab=' + tab, few, sorted)).toBe('Account');
  });

  it('marks nothing while the kind of a post is not known', () => {
    expect(at('?item=1')).toBe('');
    expect(entryOf('?collection=posts', shown, sortOut([]))).toBe('posts');
    expect(entryOf('?item=1', shown, sortOut([]), 'posts')).toBe('posts');
    expect(entryOf('?collection=tags', shown, sortOut([]))).toBe('');
  });

  it('has a place for every screen there is', () => {
    const own = ['Overview', 'Analytics', 'Pages', 'Languages', 'Media', 'More', 'Calendar', 'Forms', 'Locations', 'Head office', 'Account'];
    const placed = [...own, ...DESIGN.map(({ id }) => id), ...SETTINGS.flatMap(({ screens }) => screens.map(({ id }) => id))];
    expect(placed.sort()).toEqual([...Object.keys(SITE_TABS), ...Object.keys(SETTINGS_TABS)].sort());
    expect(partOf('Webhooks')?.label).toBe('Connections');
    expect(partOf('Preview links')?.label).toBe('People');
    // An app that people have already comes before a key that they have to buy.
    expect(partOf('AI settings')?.screens[0]?.id).toBe('AI apps');
  });
});
