import { request } from '../api/request';
import { isRecord } from '../state/guards';
import { can, type Permission } from '../state/role';
import type { ApprovalState } from './Approval';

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
  | 'media.delete';

export interface Change {
  siteId: string;
  kind: ChangeKind;
  /** What the change is about. For a new item, its collection; for a new form, nothing. */
  targetId?: string;
  /** The body that the direct route takes. */
  change?: unknown;
}

/** Headers for an owner who goes ahead without the approval. */
export type Send<T> = (headers?: Record<string, string>) => Promise<T>;

export const bypassHeader = (reason: string) => ({ 'x-gesso-approval-bypass': encodeURIComponent(reason.trim()) });

export function needsApproval(cause: unknown): boolean {
  return isRecord(cause) && cause.code === 'approval_required';
}

/** Ask for a review of a draft, exactly as the server has it now. */
export async function sendForReview(kind: 'page' | 'item', id: string): Promise<ApprovalState> {
  const path = `/${kind}s/${encodeURIComponent(id)}/approval`;
  const { revision } = await request<ApprovalState>(path);
  return request<ApprovalState>(path, { method: 'POST', body: { action: 'submit', revision, note: '' } });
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
  if (can(permission)) {
    try {
      return { value: await send() };
    } catch (cause) {
      if (!needsApproval(cause)) throw cause;
    }
  }
  const url = './approval.js';
  const { askForApproval } = import.meta.env.DEV
    ? await import('./ApprovalDialog')
    : ((await import(/* @vite-ignore */ url)) as typeof import('./ApprovalDialog'));
  return askForApproval(change, send);
}
