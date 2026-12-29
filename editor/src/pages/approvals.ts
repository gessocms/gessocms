import { isRecord } from '../state/guards';
import { can, type Permission } from '../state/role';
import { deskChanged } from './deskChanged';

/** Changes without a draft, which another person approves as a whole. */
export type ChangeKind =
  | 'item.create'
  | 'item.update'
  | 'item.unpublish'
  | 'item.delete'
  | 'appearance.update'
  | 'page.unpublish'
  | 'page.home'
  | 'page.trash'
  | 'collection.delete'
  | 'field.delete'
  | 'form.create'
  | 'form.open'
  | 'form.close'
  | 'media.delete'
  | 'media.describe'
  | 'item.end'
  | 'page.end'
  | 'item.order'
  | 'menu.words'
  | 'form.words'
  | 'site.details'
  | 'site.details.undo'
  | 'pages.publish'
  | 'import.undo'
  | 'location.change'
  | 'location.change.back'
  | 'location.trial'
  | 'location.trial.end'
  | 'location.offers'
  | 'location.where'
  | 'location.answer'
  | 'collection.update'
  | 'field.update'
  | 'field.order'
  | 'appearance.restore';

export interface Change {
  siteId: string;
  kind: ChangeKind;
  /** What the change is about. For a new item, its collection; for a new form, nothing. */
  targetId?: string;
  /** The body that the direct route takes. */
  change?: unknown;
  /** Drafts that go online with it. Nobody who wrote in one can approve it. */
  drafts?: string[];
  /** An earlier request of this person that this one stands for now. */
  corrects?: string;
  /** It was sent, and whoever sent it has read so. What asked for it can close, with what somebody wrote in it. */
  sent?: () => void;
}

/** Headers for an owner who goes ahead without the approval. */
export type Send<T> = (headers?: Record<string, string>) => Promise<T>;

export const bypassHeader = (reason: string) => ({ 'x-gesso-approval-bypass': encodeURIComponent(reason.trim()) });

export function needsApproval(cause: unknown): boolean {
  return isRecord(cause) && cause.code === 'approval_required';
}

/**
 * Make a change that somebody else may have to approve first. It goes straight
 * through when this person holds `permission` and the site asks for no review.
 * Otherwise a dialog offers to send it for review. Resolves to `undefined`
 * when the change was not made: it was sent for review, or given up.
 *
 * `change` is null for what cannot be sent for review; then only an owner can
 * go ahead.
 */
export async function withApproval<T>(
  permission: Permission,
  change: Change | null,
  send: Send<T>,
): Promise<{ value: T } | undefined> {
  // The button is off while this waits, and loses the focus with that.
  const from = document.activeElement;
  if (can(permission)) {
    try {
      return { value: await send() };
    } catch (cause) {
      if (!needsApproval(cause)) throw cause;
    }
  }
  return askFor(change, send, from);
}

/** The form that sends a change for review. Without `send`, nobody can go ahead without the approval. */
export async function askFor<T>(change: Change | null, send?: Send<T>, from = document.activeElement): Promise<{ value: T } | undefined> {
  const url = './approval.js';
  const { askForApproval } = import.meta.env.DEV
    ? await import('./ApprovalDialog')
    : ((await import(/* @vite-ignore */ url)) as typeof import('./ApprovalDialog'));
  // It waits on Home now.
  return askForApproval(change && { ...change, sent: () => { change.sent?.(); deskChanged(); } }, send, from);
}
