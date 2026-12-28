import { t } from '../words';
import { MOVED, type SETTINGS_SCREENS, type SITE_SCREENS } from './tabs';

/** What people read for each screen. */
export const SITE_TABS: Record<string, string> = {
  Overview: t('pages.settingsTabs.overview'),
  Analytics: t('pages.settingsTabs.analytics'),
  Pages: t('pages.settingsTabs.pages'),
  Languages: t('pages.settingsTabs.languages'),
  Media: t('pages.settingsTabs.media'),
  More: t('pages.menu.more'),
  Collections: t('pages.settingsTabs.collections'),
  Locations: t('pages.menu.locations'),
  Calendar: t('pages.settingsTabs.calendar'),
  Forms: t('pages.settingsTabs.forms'),
  'Head office': t('pages.menu.head_office'),
  Import: t('pages.settingsTabs.import'),
  Themes: t('pages.settingsTabs.themes'),
  Components: t('pages.settingsTabs.shared_parts'),
  Navigation: t('pages.settingsTabs.navigation'),
  Templates: t('pages.settingsTabs.templates'),
  Marketplace: t('pages.settingsTabs.marketplace'),
  Integrations: t('pages.settingsTabs.integrations'),
  'AI apps': t('pages.settingsTabs.ai_apps'),
  'AI settings': t('pages.settingsTabs.ai_settings'),
  'API keys': t('pages.settingsTabs.api_keys'),
  'Other sites': t('pages.settingsTabs.other_sites'),
  Team: t('pages.settingsTabs.team'),
  Activity: t('pages.settingsTabs.activity'),
  Account: t('pages.settingsTabs.account'),
} satisfies Record<(typeof SITE_SCREENS)[number], string>;

/** Screens about all of the site, not for people who work on a part of it. */
export const WHOLE = ['Analytics', 'AI apps', 'Import', 'Forms', 'Head office', 'Themes', 'Components', 'Navigation', 'Templates', 'Marketplace', 'Integrations', 'API keys'];

/** Tabs of the Settings screen, with their name in full. All but the first are for owners. */
export const SETTINGS_TABS: Record<string, string> = {
  'Site settings': t('pages.settingsTabs.site_settings'),
  Mail: t('pages.settingsTabs.mail'),
  Webhooks: t('pages.settingsTabs.webhooks'),
  'Preview links': t('pages.settingsTabs.preview_links'),
  'Outside code': t('pages.settingsTabs.code_from_other_services'),
  'Audit log': t('pages.settingsTabs.audit_log'),
  Backups: t('pages.settingsTabs.backups'),
} satisfies Record<(typeof SETTINGS_SCREENS)[number], string>;

export const tabLabel = (tab: string): string => SITE_TABS[tab] ?? SETTINGS_TABS[tab] ?? tab;

/** The screen that `?tab=` asks for, by the name it had when the address was written. */
export const askedTab = (search: string): string => new URLSearchParams(search).get('tab') ?? '';

/** The dashboard screen that an address names. `request`, `release`, `item` and `panel` are links in notification mail too, and apps give people the one with `change`. */
export function tabOf(search: string): string {
  const link = new URLSearchParams(search);
  if (link.has('request') || link.has('change')) return 'Overview';
  if (link.has('release')) return 'Calendar';
  if (link.has('item') || link.has('collection')) return 'Collections';
  if (link.get('panel') === 'forms') return 'Forms';
  const asked = askedTab(search);
  const tab = MOVED[asked] ?? asked;
  return Object.hasOwn(SITE_TABS, tab) || Object.hasOwn(SETTINGS_TABS, tab) ? tab : 'Overview';
}

export const tabUrl = (tab: string) => '?tab=' + encodeURIComponent(tab);
