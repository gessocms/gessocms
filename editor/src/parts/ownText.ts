import type { OwnWords, Shared, Variant } from '../state/types';
import { t } from '../words';

const isShared = (value: object): value is Shared => Object.entries(value).some(([key, one]) => key === 'looks' || typeof one !== 'object');

/** What a page says itself in a shared part, or what the part leaves to its pages, for a list of changes. */
export function ownText(value: OwnWords | Shared | Variant[]): string {
  if (Array.isArray(value)) return value.map(({ name }) => name).join('\n');
  if (!isShared(value)) return Object.values(value).flatMap(({ hidden, ...said }) => [...Object.values(said), ...(hidden ? [t('parts.ownText.left_out')] : [])]).join('\n');
  const { name, fixed, hideable, looks } = value;
  return [name, fixed && t('parts.ownText.the_same_on_every_page'), hideable && t('parts.ownText.pages_may_leave_it_out'), looks && t('parts.ownText.differs_in', { looks: Object.keys(looks).join(', ') })].filter(Boolean).join('\n');
}
