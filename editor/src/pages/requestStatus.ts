import { t } from '../words';

/** A change without a draft that waits, or waited, for an approval. */
export interface RequestSummary {
  id: string;
  siteId: string;
  kind: string;
  targetId: string;
  title: string;
  status: 'pending' | 'approved' | 'declined' | 'withdrawn' | 'stale';
  message: string;
  note: string;
  requestedBy: string | null;
  requestedAt: number;
  reviewedBy: string | null;
  reviewedAt: number | null;
  /** The day it is needed by. */
  dueOn?: string | null;
  /** Whoever asked for it still has to say what becomes of it. */
  cameBack?: boolean;
}

export const STATUS_LABELS: Record<RequestSummary['status'], string> = {
  pending: t('pages.requestLogic.waiting_for_approval'),
  approved: t('pages.requestLogic.approved'),
  declined: t('pages.review.state.changes_requested'),
  withdrawn: t('pages.requestLogic.withdrawn'),
  stale: t('pages.requestLogic.out_of_date'),
};
