import { t } from '../words';

export type TabId = 'design' | 'content' | 'ai';
export const TABS: { id: TabId; label: string }[] = [
  { id: 'design', label: t('shell.tabDefinitions.design') },
  { id: 'content', label: t('shell.tabDefinitions.pages') },
  { id: 'ai', label: t('shell.tabDefinitions.ai') },
];
