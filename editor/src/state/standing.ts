import type { Standing } from './types';

/** Where something stands that nobody has saved yet. */
export const NEW: Standing = { public: false, pending: 'none', goesLiveAt: null, review: null, unreadBy: null };

/** After an edit that the server has not answered yet. It knows whether the edit made a difference. */
export const edited = (now: Standing): Standing =>
  now.pending === 'planned' ? { ...now, olderPlan: true } : now.public && now.pending === 'none' ? { ...now, pending: 'changes' } : now;
