import type { Others } from './checks';
import { t } from '../words';

/** `changes by Ana, changes by Claude that nobody has kept`. How many there are is said by the list of them, which counts places and not saves. */
export const othersText = (others: readonly Others[]): string =>
  others.map(({ name, agent }) => {
    const who = name ?? t('publish.others.former');
    return agent ? t('publish.others.unread', { who }) : t('publish.others.changes', { who });
  }).join(', ');
