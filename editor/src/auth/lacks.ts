import { t } from '../words';

/** Names what a backup lacks. */
export const lostText = ({ lost, lostNames }: { lost: number; lostNames: string[] }) =>
  t('auth.Arrive.pictures_are_lost', { count: lost, names: lostNames.join(', ') + (lost > lostNames.length ? ' …' : '') });
