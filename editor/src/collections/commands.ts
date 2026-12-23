/** What the command palette offers, apart from what it finds on the server. */
import { SETTINGS_TABS, SITE_TABS, tabUrl } from '../pages/settingsTabs';
import type { Permission } from '../state/role';
import { newItemId } from './ids';
import { collectionUrl, lower, singular, type Collection } from './model';

export interface Command {
  id: string;
  /** What it is, for its heading in the list. */
  kind: 'Do' | 'Items' | 'Pages' | 'Collections' | 'Screens';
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
const NEEDS: Record<string, Permission> = { Inbox: 'comment', Team: 'manageTeam', 'AI settings': 'edit' };

export function commands(collections: Collection[], may: (permission: Permission) => boolean): Command[] {
  const out: Command[] = [];
  if (may('edit')) {
    for (const c of collections) {
      const one = lower(singular(c));
      out.push({ id: 'new:' + c.id, kind: 'Do', name: `New ${one}`, note: c.name, words: `create add write ${c.name}`, url: `${collectionUrl(c.id)}&new=${newItemId()}` });
    }
    out.push({ id: 'new-page', kind: 'Do', name: 'New page', words: 'create add', newPage: true });
  }
  for (const c of collections) {
    out.push({ id: c.id, kind: 'Collections', name: c.name, note: `${c.items.toLocaleString()} ${c.items === 1 ? 'item' : 'items'}`, words: singular(c), url: collectionUrl(c.id) });
    if (may('manageSchema')) {
      out.push({ id: 'fields:' + c.id, kind: 'Collections', name: `Fields of ${c.name}`, words: 'schema structure', url: collectionUrl(c.id, 'fields') });
      out.push({ id: 'settings:' + c.id, kind: 'Collections', name: `Settings of ${c.name}`, words: 'address route feed rss seo api', url: collectionUrl(c.id, 'settings') });
    }
  }
  for (const tab of SITE_TABS) {
    if (!NEEDS[tab] || may(NEEDS[tab])) out.push({ id: tab, kind: 'Screens', name: tab, url: tabUrl(tab) });
  }
  if (may('manageSettings')) {
    for (const [tab, label] of SETTINGS_TABS) out.push({ id: tab, kind: 'Screens', name: tab, words: `settings ${label}`, url: tabUrl(tab) });
  } else out.push({ id: 'Site settings', kind: 'Screens', name: 'Site settings', url: tabUrl('Site settings') });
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
  if (!search.trim()) return all.filter((c) => c.kind === 'Do').slice(0, 6);
  return all
    .map((command) => ({ command, value: score(search, command.name, command.words) }))
    .filter(({ value }) => value)
    .sort((a, b) => b.value - a.value)
    .map(({ command }) => command)
    .slice(0, 8);
}
