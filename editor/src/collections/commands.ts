/** What the command palette offers, apart from what it finds on the server. */
import { SETTINGS_TABS, SITE_TABS, tabLabel, tabUrl } from '../pages/settingsTabs';
import type { Permission } from '../state/role';
import { newItemId } from './ids';
import { collectionUrl, lower, singular, type Collection } from './model';
import { t } from '../words';

export interface Command {
  id: string;
  /** What it is, for its heading in the list. */
  kind: 'do' | 'items' | 'pages' | 'collections' | 'screens';
  name: string;
  /** More to tell it from others with the same name. */
  note?: string;
  /** Other words that somebody may type for it. */
  words?: string;
  /** Where it leads. `page` leaves the dashboard. */
  url?: string;
  page?: string;
  /** Opens the dialog for a new page. */
  newPage?: boolean;
}

/** The screens of the dashboard that need more than a look. */
const NEEDS: Record<string, Permission> = {
  Media: 'edit', Forms: 'publish', Import: 'manageSchema', Themes: 'design', Components: 'design', Templates: 'design', Collections: 'design', Navigation: 'publish',
  Marketplace: 'edit', Integrations: 'edit', Team: 'manageTeam', 'AI settings': 'edit',
};

export function commands(collections: Collection[], may: (permission: Permission) => boolean): Command[] {
  const out: Command[] = [];
  if (may('edit')) {
    for (const c of collections) {
      const one = lower(singular(c));
      out.push({ id: 'new:' + c.id, kind: 'do', name: t('collections.commands.new', { one }), note: c.name, words: t('collections.commands.create_add_write', { name: c.name }), url: `${collectionUrl(c.id)}&new=${newItemId()}` });
    }
    out.push({ id: 'new-page', kind: 'do', name: t('collections.commands.new_page'), words: t('collections.commands.create_add'), newPage: true });
  }
  for (const c of collections) {
    out.push({ id: c.id, kind: 'collections', name: c.name, note: `${c.items.toLocaleString()} ${c.items === 1 ? t('collections.commands.item') : t('collections.commands.items')}`, words: singular(c), url: collectionUrl(c.id) });
    if (may('manageSchema')) {
      out.push({ id: 'fields:' + c.id, kind: 'collections', name: t('collections.commands.fields_of', { name: c.name }), words: t('collections.commands.schema_structure'), url: collectionUrl(c.id, 'fields') });
      out.push({ id: 'settings:' + c.id, kind: 'collections', name: t('collections.commands.settings_of', { name: c.name }), words: t('collections.commands.address_route_feed_rss_seo'), url: collectionUrl(c.id, 'settings') });
    }
  }
  for (const [tab, name] of Object.entries(SITE_TABS)) {
    // It is there only when the menu is full, and the menu says so.
    if (tab === 'More') continue;
    if (!NEEDS[tab] || may(NEEDS[tab])) out.push({ id: tab, kind: 'screens', name, url: tabUrl(tab) });
  }
  if (may('manageSettings')) {
    for (const [tab, name] of Object.entries(SETTINGS_TABS)) out.push({ id: tab, kind: 'screens', name, words: t('collections.commands.settings', { name }), url: tabUrl(tab) });
  } else out.push({ id: 'Site settings', kind: 'screens', name: tabLabel('Site settings'), url: tabUrl('Site settings') });
  return out;
}

const plain = (text: string) => text.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase();

/** How well a text answers a search: 0 not at all. Every word has to start a word of it. */
export function score(search: string, name: string, words = ''): number {
  const wanted = plain(search).split(/\s+/).filter(Boolean);
  if (!wanted.length) return 1;
  const title = plain(name);
  const all = `${title} ${plain(words)}`.split(/[\s/&()-]+/);
  if (!wanted.every((word) => all.some((w) => w.startsWith(word)))) return 0;
  const typed = wanted.join(' ');
  return title === typed ? 5 : title.startsWith(typed) ? 4 : wanted.every((word) => title.split(/\s+/).some((w) => w.startsWith(word))) ? 3 : 2;
}

/** The commands that fit, the best ones first. Without a search: what people do most. */
export function matching(all: Command[], search: string): Command[] {
  if (!search.trim()) return all.filter((c) => c.kind === 'do').slice(0, 6);
  return all
    .map((command) => ({ command, value: score(search, command.name, command.words) }))
    .filter(({ value }) => value)
    .sort((a, b) => b.value - a.value)
    .map(({ command }) => command)
    .slice(0, 8);
}
