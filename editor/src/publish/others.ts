import type { Others } from './checks';
import { t } from '../words';

/** `3 changes by Ana, 1 change by Claude that nobody has kept`. */
export const othersText = (others: readonly Others[]): string =>
  others.map(({ name, agent, edits }) => {
    const who = name ?? t('publish.others.former');
    return agent ? t('publish.others.unread', { count: edits, who }) : t('publish.others.changes', { count: edits, who });
  }).join(', ');
