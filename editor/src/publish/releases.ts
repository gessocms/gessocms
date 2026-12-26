/** A release: drafts and changes that are reviewed, planned, published and put back together. */
import { request } from '../api/request';
import type { Standing } from '../state/types';
import type { Others } from './checks';
import type { Person } from './Ask';

export interface Entry {
  id: string;
  kind: 'page' | 'item' | 'appearance.update' | 'redirect.create' | 'unpublish';
  targetId: string;
  title: string;
  /** Its name, on a site with several languages. */
  language?: string;
  collectionId?: string;
  seen: string;
  gone: boolean;
  settled: boolean;
  standing?: Standing;
  needsApproval: boolean;
  waiting: Others[];
  allowed: boolean;
  change?: { parts?: string[]; from?: string; to?: string };
}

export interface Listed {
  id: string;
  name: string;
  state: 'open' | 'planned' | 'published' | 'put_back';
  review: 'none' | 'in_review' | 'changes_requested' | 'approved';
  publishAt: string | null;
  entries: number;
}

export interface Release extends Omit<Listed, 'entries'> {
  siteId: string;
  note: string;
  reviewNote: string;
  /** Why the last plan did not put it online. */
  reason: string | null;
  publishedAt: number | null;
  entries: Entry[];
  submittedBy: string | null;
  reviewedBy: string | null;
  plannedBy: string | null;
  publishedBy: string | null;
  asked: Person[];
  dueOn: string | null;
  canAsk: Person[];
  /** Something in it was changed after it was sent for a review. */
  moved: boolean;
  conflict: 'submitted' | 'edited' | null;
  can: { edit: boolean; submit: boolean; approve: boolean; requestChanges: boolean; publish: boolean; putBack: boolean; bypass: boolean };
}

export interface InTheWay {
  id: string;
  title: string;
  message: string;
}

export interface Candidate {
  kind: 'page' | 'item';
  id: string;
  title: string;
  page_kind?: string;
  /** What the site calls the content of an item. */
  collection?: string;
  language?: string;
}

export const releaseUrl = (id: string): string => '?release=' + encodeURIComponent(id);
export const releasePath = (id: string): string => '/releases/' + encodeURIComponent(id);
export const listReleases = (site: string, signal?: AbortSignal) =>
  request<{ releases: Listed[]; canEdit: boolean }>(`/sites/${encodeURIComponent(site)}/releases`, { signal });
export const createRelease = (site: string, name: string, from?: string) =>
  request<Release>(`/sites/${encodeURIComponent(site)}/releases`, { method: 'POST', body: { name, from } });

/** What was on the screen, so that nothing goes along that nobody saw. */
export const seenOf = ({ entries }: Pick<Release, 'entries'>) => entries.map(({ id, seen }) => ({ id, seen }));

/** Where the draft of an entry is written. */
export const draftUrl = ({ kind, targetId, gone }: Entry): string | undefined =>
  gone || (kind !== 'page' && kind !== 'item') ? undefined : `?${kind}=${encodeURIComponent(targetId)}`;
