import { request } from '../api/request';

/** A link that shows a draft to somebody without an account. */
export interface PreviewLink {
  id: string;
  /** Shows the whole draft site instead of one draft. */
  whole: boolean;
  password: boolean;
  comments: boolean;
  by: string | null;
  createdAt: number;
  expiresAt: number;
  /** Not when it has run out, or its maker may not share any more. */
  works: boolean;
  mayWithdraw: boolean;
}

export interface Links {
  links: PreviewLink[];
  /** The draft has an address to be shown at. */
  hasPage: boolean;
  /** Whether this person may share the whole draft site. */
  maySite: boolean;
}

/** What is shared. */
export interface Draft {
  kind: 'page' | 'item';
  id: string;
  siteId: string;
  /** What people call it: "page", "post". */
  noun: string;
  /** Resolves once the server has every edit. */
  save: () => Promise<unknown>;
}

export interface Wish {
  days: number;
  password?: string;
  comments: boolean;
}

const of = (draft: Draft) => `/${draft.kind}s/${encodeURIComponent(draft.id)}/preview-links`;

export const readLinks = (draft: Draft, signal?: AbortSignal) => request<Links>(of(draft), { signal });

/** The address is in this answer only. */
export const makeLink = (draft: Draft, whole: boolean, wish: Wish) =>
  request<PreviewLink & { url: string }>(
    whole ? `/sites/${encodeURIComponent(draft.siteId)}/preview-links` : of(draft),
    { method: 'POST', body: wish },
  );

export const withdrawLink = (id: string) => request<void>('/preview-links/' + encodeURIComponent(id), { method: 'DELETE' });
