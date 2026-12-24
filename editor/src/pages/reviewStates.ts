import { t } from '../words';

/** Where a review stands. `needed`: the site asks for one, and nobody has sent it yet. */
export const STATE = {
  unenrolled: t('pages.review.state.unenrolled'),
  needed: t('pages.review.state.needed'),
  draft: t('pages.review.state.draft'),
  in_review: t('pages.review.state.in_review'),
  changes_requested: t('pages.review.state.changes_requested'),
  approved: t('pages.review.state.approved'),
};
