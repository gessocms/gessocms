import { t } from '../words';

/** Choices of a list, by the name the server gives them. They overlap: what is live can have changes. */
export const FILTERS = {
  '': t('publish.states.filters.all'),
  draft: t('publish.states.filters.draft'),
  live: t('publish.states.filters.live'),
  changed: t('publish.states.filters.changed'),
  scheduled: t('publish.states.filters.scheduled'),
  approved: t('publish.states.review.approved'),
  trashed: t('publish.states.filters.trashed'),
};
