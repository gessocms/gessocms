/** What the command palette offers, apart from what it finds on the server. */
import { SETTINGS_TABS, SITE_TABS, tabLabel, tabUrl, WHOLE } from '../pages/settingsTabs';
import type { Permission } from '../state/role';
import { newItemId } from './ids';
import { collectionUrl, lacksPosts, lower, singular, type Collection } from './model';
import { stored } from './remember';
import { t } from '../words';

export interface Command {
  id: string;
  /** What it is, for its heading in the list. */
  kind: 'here' | 'do' | 'items' | 'found' | 'collections' | 'screens';
  name: string;
  /** More to tell it from others with the same name. */
  note?: string;
  /** Other words that somebody may type for it. */
  words?: string;
  /** Where it leads. `page` leaves the dashboard. */
  url?: string;
  page?: string;
  /** Makes a place for posts, and opens an empty one. */
  posts?: boolean;
  /** Opens the dialog for a new page. */
  newPage?: boolean;
  /** Of an item: the collection it is in. */
  collection?: string;
  /** What was found, between the words around it. */
  around?: [string, string, string];
  /** Something to do with the page that is open. */
  run?: () => void;
  /** Goes on with the search instead of leaving it. */
  more?: string;
}

/** The screens of the dashboard that need more than a look. */
const NEEDS: Record<string, Permission> = {
  Media: 'edit', Forms: 'publish', Import: 'manageSchema', Themes: 'design', Components: 'design', Templates: 'design', Collections: 'design', Navigation: 'publish',
  Marketplace: 'edit', Integrations: 'edit', Team: 'manageTeam', 'AI settings': 'edit',
};

/** Other words for a screen, from what people come to do there. */
const WORDS: Record<string, string> = {
  Account: t('collections.commands.password_sign_in'),
  'AI settings': t('collections.commands.ai_help'),
  'AI apps': t('collections.commands.chatgpt_claude_keys'),
  Activity: t('collections.commands.undo_history'),
  Analytics: t('collections.commands.visitors_views'),
  'API keys': t('collections.commands.api_programs'),
  'Audit log': t('collections.commands.audit_who'),
  Calendar: t('collections.commands.schedule_plan'),
  Collections: t('collections.commands.trash_of_collections'),
  Components: t('collections.commands.phone_opening_hours'),
  Forms: t('collections.commands.forms_responses'),
  'Head office': t('collections.commands.head_office_chain'),
  Import: t('collections.commands.settings_import'),
  Integrations: t('collections.commands.api_read'),
  Languages: t('collections.commands.translate_languages'),
  Locations: t('collections.commands.branches_shops'),
  Marketplace: t('collections.commands.addons_install'),
  Media: t('collections.commands.pictures_gallery'),
  Navigation: t('collections.commands.menu_header_footer'),
  Overview: t('collections.commands.comments_reviews'),
  Mail: t('collections.commands.mail_server'),
  Backups: t('collections.commands.backup_copy'),
  'Other sites': t('collections.commands.other_sites_staging'),
  'Outside code': t('collections.commands.code_embed'),
  'Preview links': t('collections.commands.share_guests'),
  Pages: t('collections.commands.trash_deleted_restore'),
  'Site settings': t('collections.commands.domain_language'),
  Team: t('collections.commands.people_users_roles'),
  Templates: t('collections.commands.design_layouts'),
  Themes: t('collections.commands.design_fonts'),
  Webhooks: t('collections.commands.webhooks_tell'),
};

/** Whether the menu, as somebody saw it last, leads to a screen. */
export const inMenu = (siteId: string, screen: string): boolean =>
  !!(stored('gesso:menu:' + siteId) as { entries?: { id: string }[] } | null)?.entries?.some(({ id }) => id === screen);

/**
 * `part`: where somebody works who has a part of the site only.
 * `sites`: somebody put them on the list of another site. Without one, only an owner has something to do there.
 */
export function commands(every: Collection[], may: (permission: Permission) => boolean, part?: { kind: string }[], sites = false): Command[] {
  const collections = every.filter((c) => c.mine !== false);
  const out: Command[] = [];
  if (may('edit')) {
    for (const c of collections) {
      if (c.adds === false) continue;
      const one = lower(singular(c));
      out.push({ id: 'new:' + c.id, kind: 'do', name: t('collections.commands.new', { one }), note: c.name, words: t('collections.commands.create_add_write', { name: c.name }), url: `${collectionUrl(c.id)}&new=${newItemId()}` });
    }
    if (lacksPosts(collections) && may('manageSchema')) out.push({ id: 'new-posts', kind: 'do', name: t('collections.posts.start'), words: t('collections.posts.words'), posts: true });
    if (!part || part.some(({ kind }) => kind === 'folder')) out.push({ id: 'new-page', kind: 'do', name: t('collections.commands.new_page'), words: t('collections.commands.create_add'), newPage: true });
  }
  for (const c of collections) {
    out.push({ id: c.id, kind: 'collections', name: c.name, note: `${c.items.toLocaleString()} ${c.items === 1 ? t('collections.commands.item') : t('collections.commands.items')}`, words: `${singular(c)} ${t('collections.commands.unpublish')}`, url: collectionUrl(c.id) });
    if (may('manageSchema')) {
      out.push({ id: 'fields:' + c.id, kind: 'collections', name: t('collections.commands.fields_of', { name: c.name }), words: t('collections.commands.schema_structure'), url: collectionUrl(c.id, 'fields') });
      out.push({ id: 'settings:' + c.id, kind: 'collections', name: t('collections.commands.settings_of', { name: c.name }), words: t('collections.commands.address_route_feed_rss_seo'), url: collectionUrl(c.id, 'settings') });
    }
  }
  // The settings come first. Others know the opening hours too, but most sites write them there.
  if (may('manageSettings')) {
    for (const [tab, name] of Object.entries(SETTINGS_TABS)) out.push({ id: tab, kind: 'screens', name, words: `${t('collections.commands.settings', { name })} ${WORDS[tab] ?? ''}`, url: tabUrl(tab) });
  }
  for (const [tab, name] of Object.entries(SITE_TABS)) {
    // It is there only when the menu is full, and the menu says so.
    if (tab === 'More' || (part && WHOLE.includes(tab))) continue;
    if (tab === 'Other sites' && !sites && !may('manageSettings')) continue;
    if (!NEEDS[tab] || may(NEEDS[tab])) out.push({ id: tab, kind: 'screens', name, words: WORDS[tab], url: tabUrl(tab) });
  }
  if (!may('manageSettings')) out.push({ id: 'Site settings', kind: 'screens', name: tabLabel('Site settings'), words: WORDS['Site settings'], url: tabUrl('Site settings') });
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
