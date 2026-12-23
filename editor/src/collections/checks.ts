/** What the server says about a draft before it goes live. */
import { request } from '../api/request';

export interface Finding {
  code: string;
  level: 'stop' | 'warn' | 'note';
  title: string;
  message: string;
  /** Keys of the fields it is about. */
  fields?: string[];
}

/** Something the draft names that visitors do not see yet. */
export interface NamedDraft {
  id: string;
  title: string;
  kind: 'item' | 'template' | 'page';
}

export interface Checks {
  path: string | null;
  findings: Finding[];
  drafts: NamedDraft[];
}

export const checkItem = (id: string, signal?: AbortSignal) =>
  request<Checks>(`/items/${encodeURIComponent(id)}/checks`, { signal });

/** Whether anybody has to look before this goes out. What is only good to know can wait. */
export const needsALook = ({ findings, drafts }: Checks) => drafts.length > 0 || findings.some((f) => f.level !== 'note');
