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
  /** Ids of drafts. It is settled once one of them goes out too. */
  drafts?: string[];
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
  /** False while it still has contact data of the starter, or cannot be published at all. */
  ready: boolean;
  /** Came with the starter, and nobody has changed it. */
  sample?: boolean;
  /** The menu, the header or the footer leads there. */
  in_menu?: boolean;
  /** When it goes live by itself. */
  scheduled_for?: string;
  /** What to look at in it, the worst first. */
  findings: Finding[];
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
/** What was not ready when somebody left it out is worth another question once it is. */
const markOf = ({ id, ready }: NamedDraft) => (ready ? id : id + '!');
export function rememberLeft(drafts: NamedDraft[], chosen: ReadonlySet<string>): void {
  const marks = drafts.filter((draft) => draft.suggested && !chosen.has(draft.id)).map(markOf);
  store(LEFT, [...leftOut().filter((mark) => !drafts.some(({ id }) => mark === id || mark === id + '!')), ...marks].slice(-200));
}

const isNew = (draft: NamedDraft, left: string[]) => draft.suggested && !left.includes(draft.id) && !left.includes(markOf(draft));

/** Whether there is a draft that nobody has decided about. */
export const asks = (drafts: NamedDraft[] = [], left = leftOut()): boolean => drafts.some((draft) => isNew(draft, left));

/** What goes out too unless somebody says otherwise. */
export const chosenAtFirst = (drafts: NamedDraft[] = [], left = leftOut()): Set<string> =>
  new Set(drafts.filter((draft) => draft.ready && isNew(draft, left)).map((draft) => draft.id));

/** What is still to look at in a draft when these go out. */
export const openIn = ({ id, findings, ready }: NamedDraft, going: ReadonlySet<string>): Finding[] =>
  findings.filter((f) => (going.has(id) ? !f.drafts?.some((other) => going.has(other)) : !ready && keepsBack(f)));
const keepsBack = ({ level, code }: Finding) => level === 'stop' || code === 'sample_address';

/** The worst that is open in the drafts that are chosen: something the server refuses, or something visitors would notice. */
export function worstOf(drafts: NamedDraft[], chosen: ReadonlySet<string>): 'stop' | 'warn' | undefined {
  const levels = drafts.filter(({ id }) => chosen.has(id)).flatMap((draft) => openIn(draft, chosen).map((f) => f.level));
  return levels.includes('stop') ? 'stop' : levels.includes('warn') ? 'warn' : undefined;
}

/** Said by the list of drafts, in better words. */
export const LISTED = ['reference_draft', 'template_draft', 'link_draft', 'list_drafts'];

/** Whether anybody has to look before this goes out. What is only good to know can wait. */
export const needsALook = ({ findings, drafts }: Checks) =>
  asks(drafts) || findings.some((f) => f.level === 'stop' || (f.level === 'warn' && !(LISTED.includes(f.code) && drafts.some((draft) => draft.suggested))));
