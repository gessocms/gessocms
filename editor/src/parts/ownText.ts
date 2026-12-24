import type { OwnWords } from '../state/types';

/** All that a page says itself in a shared part, for a list of changes. */
export const ownText = (own: OwnWords): string => Object.values(own).flatMap((said) => Object.values(said)).join('\n');
