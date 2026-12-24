import { t } from '../words';
import type { SETTINGS_SCREENS, SITE_SCREENS } from './tabs';

/** What people read for each screen. */
export const SITE_TABS: Record<string, string> = {
  Overview: t('pages.settingsTabs.overview'),
  Inbox: t('pages.settingsTabs.inbox'),
  Analytics: t('pages.settingsTabs.analytics'),
  Pages: t('pages.settingsTabs.pages'),
  Collections: t('pages.settingsTabs.collections'),
  Calendar: t('pages.settingsTabs.calendar'),
  Forms: t('pages.settingsTabs.forms'),
  Import: t('pages.settingsTabs.import'),
  Themes: t('pages.settingsTabs.themes'),
  Components: t('pages.settingsTabs.shared_parts'),
  Navigation: t('pages.settingsTabs.navigation'),
  Marketplace: t('pages.settingsTabs.marketplace'),
  Plugins: t('pages.settingsTabs.plugins'),
  Integrations: t('pages.settingsTabs.integrations'),
  'AI settings': t('pages.settingsTabs.ai_settings'),
  Team: t('pages.settingsTabs.team'),
  Activity: t('pages.settingsTabs.activity'),
  Account: t('pages.settingsTabs.account'),
} satisfies Record<(typeof SITE_SCREENS)[number], string>;

/** Tabs of the Settings screen, with their name in full. All but the first are for owners. */
export const SETTINGS_TABS: Record<string, string> = {
  'Site settings': t('pages.settingsTabs.site_settings'),
  Mail: t('pages.settingsTabs.mail'),
  Webhooks: t('pages.settingsTabs.webhooks'),
  'Audit log': t('pages.settingsTabs.audit_log'),
  Backups: t('pages.settingsTabs.backups'),
} satisfies Record<(typeof SETTINGS_SCREENS)[number], string>;

export const tabLabel = (tab: string): string => SITE_TABS[tab] ?? SETTINGS_TABS[tab] ?? tab;

/** The dashboard screen that an address names. `request`, `item` and `panel` are links in notification mail too. */
export function tabOf(search: string): string {
  const link = new URLSearchParams(search);
  if (link.has('request')) return 'Inbox';
  if (link.has('item') || link.has('collection')) return 'Collections';
  if (link.get('panel') === 'forms') return 'Forms';
  const tab = link.get('tab') ?? '';
  return Object.hasOwn(SITE_TABS, tab) || Object.hasOwn(SETTINGS_TABS, tab) ? tab : 'Overview';
}

export const tabUrl = (tab: string) => '?tab=' + encodeURIComponent(tab);
