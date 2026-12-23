/** What the server says about a draft before it goes live. */
import { request } from '../api/request';
import { stored, store } from './remember';

export interface Finding {
  code: string;
  level: 'stop' | 'warn' | 'note';
  title: string;
  message: string;
  /** Keys of the fields it is about. */
  fields?: string[];
}

/** A draft that can go out in the same step. */
export interface NamedDraft {
  id: string;
  title: string;
  kind: 'item' | 'template' | 'page';
  /** Where visitors would find it. */
  path?: string;
  /** Name of the collection of an item. */
  collection?: string;
  /** Without it, visitors would miss something. */
  suggested: boolean;
  /** Came with the starter, and nobody has changed it. */
  sample?: boolean;
  /** The menu, the header or the footer leads there. */
  in_menu?: boolean;
  /** When it goes live by itself. */
  scheduled_for?: string;
}

export interface Checks {
  path: string | null;
  findings: Finding[];
  drafts: NamedDraft[];
}

export const checkItem = (id: string, signal?: AbortSignal) =>
  request<Checks>(`/items/${encodeURIComponent(id)}/checks`, { signal });

/** Drafts that somebody left out before. They stay on the list, but nobody is asked about them again. */
const LEFT = 'gesso.left-out';
const leftOut = (): string[] => [stored(LEFT) ?? []].flat() as string[];
export function rememberLeft(drafts: NamedDraft[], chosen: ReadonlySet<string>): void {
  const ids = drafts.filter((draft) => draft.suggested && !chosen.has(draft.id)).map((draft) => draft.id);
  store(LEFT, [...leftOut().filter((id) => !drafts.some((draft) => draft.id === id)), ...ids].slice(-200));
}

/** What goes out too unless somebody says otherwise. */
export const chosenAtFirst = (drafts: NamedDraft[] = [], left = leftOut()): Set<string> =>
  new Set(drafts.filter((draft) => draft.suggested && !left.includes(draft.id)).map((draft) => draft.id));

/** Said by the list of drafts, in better words. */
export const LISTED = ['reference_draft', 'template_draft', 'link_draft', 'list_drafts'];

/** Whether anybody has to look before this goes out. What is only good to know can wait. */
export const needsALook = ({ findings, drafts }: Checks) =>
  chosenAtFirst(drafts).size > 0 || findings.some((f) => f.level === 'stop' || (f.level === 'warn' && !(LISTED.includes(f.code) && drafts.some((draft) => draft.suggested))));
