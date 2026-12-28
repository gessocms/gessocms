import { request, RequestError } from '../api/request';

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
  /** Who it is for, in the words of its maker. */
  note: string | null;
  /** How many conversations guests began through it. */
  talks: number;
  mayDeleteTalks: boolean;
  /** In the list of a whole site: the draft that it shows, */
  about?: { type: 'page' | 'item'; id: string; title: string };
  /** which has no address at the moment, for one because it is in the trash. */
  hidden?: boolean;
}

export interface Links {
  links: PreviewLink[];
  /** The draft has an address to be shown at. */
  hasPage: boolean;
  /** Whether this person may share the whole draft site. */
  maySite: boolean;
  /** Set in the demo: what is switched off here, as a sentence. */
  demo?: string;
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
  note?: string;
  comments: boolean;
}

const of = (draft: Draft) => `/${draft.kind}s/${encodeURIComponent(draft.id)}/preview-links`;

export const readLinks = (draft: Draft, signal?: AbortSignal) => request<Links>(of(draft), { signal });

/** Where a new link leads. Known for this once. */
export interface Addresses {
  /** As Gesso shows it. Not for items that have no page here. */
  url?: string;
  /** On the site's own front end, if it has one that shows drafts. */
  front?: string;
}

export const makeLink = (draft: Draft, whole: boolean, wish: Wish) =>
  request<PreviewLink & Addresses>(
    whole ? `/sites/${encodeURIComponent(draft.siteId)}/preview-links` : of(draft),
    // A link to the whole site opens where it was made.
    { method: 'POST', body: whole ? { ...wish, from: draft.id } : wish },
  );

export const readAllLinks = (siteId: string, signal?: AbortSignal) =>
  request<{ links: PreviewLink[] }>(`/sites/${encodeURIComponent(siteId)}/preview-links`, { signal });

/** `comments` deletes what guests began to talk about through it as well. False when somebody else was faster. */
export const withdrawLink = (id: string, comments = false) =>
  request<void>('/preview-links/' + encodeURIComponent(id) + (comments ? '?comments=true' : ''), { method: 'DELETE' })
    .then(() => true, (cause) => {
      if (cause instanceof RequestError && cause.status === 404) return false;
      throw cause;
    });
