/**
 * The names of the screens in addresses, also in those of mail that was sent, so
 * they never change. What people read for them is in settingsTabs.ts.
 */
export const SITE_SCREENS = [
  'Overview', 'Analytics', 'Pages', 'Languages', 'Media', 'More', 'Collections', 'Calendar', 'Locations', 'Head office', 'Forms', 'Import', 'Themes', 'Components', 'Navigation', 'Templates', 'Marketplace',
  'Integrations', 'AI apps', 'AI settings', 'API keys', 'Other sites', 'Team', 'Activity', 'Account',
] as const;

/** Tabs of the Settings screen. All but the first are for owners. */
export const SETTINGS_SCREENS = ['Site settings', 'Mail', 'Webhooks', 'Preview links', 'Outside code', 'Audit log', 'Backups'] as const;

/** Screens that are gone, and where their addresses lead now. */
export const MOVED: Record<string, (typeof SITE_SCREENS)[number]> = { Inbox: 'Overview', Plugins: 'Marketplace' };
