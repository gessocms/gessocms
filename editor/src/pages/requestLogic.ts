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
}

export interface RequestView extends RequestSummary {
  /** Names exactly what is shown here; a decision sends it back. */
  digest: string;
  changes: { path: string; before: unknown; after: unknown }[];
  moreChanges: number;
  /** The target changed since, so it can no longer be approved. */
  outdated: boolean;
  canApprove: boolean;
  conflict: 'submitted' | 'permission' | null;
  canDecline: boolean;
  canWithdraw: boolean;
}

export const STATUS_LABELS: Record<RequestSummary['status'], string> = {
  pending: 'Waiting for approval',
  approved: 'Approved',
  declined: 'Declined',
  withdrawn: 'Withdrawn',
  stale: 'Out of date',
};

/** A value as a reviewer reads it. */
export function shown(value: unknown): string {
  if (value === null || value === undefined) return 'nothing';
  if (value === '') return '(empty)';
  return typeof value === 'string' ? value : JSON.stringify(value);
}

/** Why this person can only look, or what will happen when they approve. */
export function requestHint(view: RequestView): string {
  if (view.status !== 'pending') return '';
  if (view.outdated) return 'What this would change is different now, so it cannot be approved. Ask for it to be sent again.';
  if (view.conflict === 'submitted') return 'You sent this request, so somebody else has to approve it.';
  if (view.conflict === 'permission') return 'Neither of you may make this change. An editor or owner has to approve it.';
  return view.canApprove ? 'Approving makes this change on the site at once.' : 'This request waits for somebody who can approve it.';
}
