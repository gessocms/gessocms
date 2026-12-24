import { t } from '../words';

/**
 * What people read for each screen. The names before the colon are in addresses,
 * also those of mail that was sent, so they never change.
 */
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
};

/** Tabs of the Settings screen, with their name in full. All but the first are for owners. */
export const SETTINGS_TABS: Record<string, string> = {
  'Site settings': t('pages.settingsTabs.site_settings'),
  Mail: t('pages.settingsTabs.mail'),
  Webhooks: t('pages.settingsTabs.webhooks'),
  'Audit log': t('pages.settingsTabs.audit_log'),
  Backups: t('pages.settingsTabs.backups'),
};

export const tabLabel = (tab: string): string => SITE_TABS[tab] ?? SETTINGS_TABS[tab] ?? tab;

/** The dashboard screen that an address names. `request`, `item` and `panel` are links in notification mail too. */
export function tabOf(search: string): string {
  const link = new URLSearchParams(search);
  if (link.has('request')) return t('pages.settingsTabs.inbox');
  if (link.has('item') || link.has('collection')) return t('pages.settingsTabs.collections');
  if (link.get('panel') === 'forms') return t('pages.settingsTabs.forms');
  const tab = link.get('tab') ?? '';
  return Object.hasOwn(SITE_TABS, tab) || Object.hasOwn(SETTINGS_TABS, tab) ? tab : t('pages.settingsTabs.overview');
}

export const tabUrl = (tab: string) => '?tab=' + encodeURIComponent(tab);
