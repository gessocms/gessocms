/** What the server says about a draft before it goes live. */
import { request, RequestError } from '../api/request';
import { stored, store } from '../collections/remember';
import type { Standing } from '../state/types';
import { t } from '../words';

export interface Finding {
  code: string;
  level: 'stop' | 'warn' | 'note';
  title: string;
  message: string;
  /** Keys of the fields it is about. */
  fields?: string[];
  /** Ids of the blocks it is about. */
  nodes?: string[];
  /** Addresses it is about. */
  links?: string[];
  /** Visitors see the same now, at the same place. */
  known?: boolean;
  /** Ids of drafts. It is settled once one of them goes out too. */
  drafts?: string[];
  /** What is still as it came with an example, each with its block or field. */
  samples?: { text: string; what: string; at?: string }[];
  /** Other places that have to change as well. Without an id: above and below every page. */
  places?: { id: string | null; kind: string; title: string }[];
  /** Where the translation that it is about stands beside its original. */
  translation?: { lang: string; kind: 'page' | 'item'; id: string };
  /** Changes for many locations that it is about. */
  changes?: { id: string; title: string }[];
}

/** A draft that can go out in the same step. */
export interface NamedDraft {
  id: string;
  title: string;
  kind: 'item' | 'template' | 'page' | 'part';
  /** What this says is about the draft as it was then. Goes back with it. */
  seen: string;
  /** Visitors see an older version of it. */
  public?: boolean;
  /** Where visitors would find it. */
  path?: string;
  /** Name of the collection of an item. */
  collection?: string;
  /** Without it, visitors would miss something. */
  suggested: boolean;
  /** False while somebody has to look at it first: it has contact data of the starter, text of others, waits for a review, or cannot be published at all. */
  ready: boolean;
  /** Changes of others that go online with it. */
  waiting?: Others[];
  /** Somebody else has to approve it first. */
  review?: boolean;
  /** Came with the starter, and nobody has changed it. */
  sample?: boolean;
  /** The menu, the header or the footer leads there. */
  in_menu?: boolean;
  /** The agent that wrote it, while nobody has read it. It is never chosen beforehand. */
  unreadBy?: string;
  /** When it goes live by itself. */
  scheduled_for?: string;
  /** The release that it waits in. */
  release?: Belongs;
  /** What to look at in it, the worst first. */
  findings: Finding[];
}

/** Changes by somebody else that go online with this draft. */
export interface Others {
  /** Absent for an account that is gone. */
  name: string | null;
  /** An agent wrote them, and nobody has kept them. */
  agent: boolean;
  edits: number;
  at: number;
}

/** The date a draft goes online by itself. Publishing it earlier ends that. */
export interface Planned {
  publishAt: string;
  by: string | null;
  you: boolean;
  /** It takes the draft along as it is now. */
  current: boolean;
}

export interface Belongs {
  id: string;
  name: string;
  publishAt: string | null;
}

export interface Checks {
  /** What this answer is about. Publishing sends it back, and the server refuses when the draft has moved. */
  seen: string;
  /** Where the draft will be. */
  path: string | null;
  /** The same with the public address of the site, once it has one. */
  url: string | null;
  /** Where visitors find it now. */
  live: string | null;
  findings: Finding[];
  drafts: NamedDraft[];
  standing: Standing;
  waiting: Others[];
  plan?: Planned | null;
  /** The release that it waits in, with its day once it is planned. */
  release?: Belongs | null;
  /** Somebody else has to approve it first. */
  review: boolean;
  /** Whether the menu leads there, or to `list`. `null`: it cannot be put there with this. */
  menu: boolean | null;
  /** `false` for the first translation that goes online while nothing leads to the other languages. */
  languages?: boolean | null;
  /** The page that lists these items, while the first of them goes online. */
  list?: { id: string; title: string; online: boolean } | null;
  /** Where visitors see this shared part. `null` for everything else. */
  shownOn?: { pages: number; everywhere: boolean } | null;
  /** What it lays out, such as `Courses`, when it is a layout and no page of its own. */
  lays?: string | null;
  /** Public, nothing new to look at, and only what this person wrote or kept. */
  atOnce: boolean;
}

export const checksOf = (kind: 'page' | 'item', id: string, signal?: AbortSignal) =>
  request<Checks>(`/${kind}s/${encodeURIComponent(id)}/checks`, { signal });

/** The server refused, because a draft is not what somebody was shown. It says which one. */
export const isMoved = (cause: unknown): cause is RequestError =>
  cause instanceof RequestError && (cause.code === 'moved' || cause.code === 'look_first');

/** A draft that goes along, as it was shown. */
export interface Along {
  id: string;
  seen: string;
}
export const along = (drafts: readonly NamedDraft[], chosen: ReadonlySet<string>): Along[] =>
  drafts.filter(({ id }) => chosen.has(id)).map(({ id, seen }) => ({ id, seen }));

/** What stays chosen when the server was asked again: the drafts that are what they were. */
export const stillChosen = (before: readonly NamedDraft[], now: readonly NamedDraft[], chosen: ReadonlySet<string>): Set<string> =>
  new Set(along(now, chosen).filter(({ id, seen }) => before.some((old) => old.id === id && old.seen === seen)).map(({ id }) => id));

/** Whether a shared part stays out of sight: no page that visitors see has it, and none goes out with it. */
export const isUnseen = ({ shownOn, drafts }: Checks, going?: ReadonlySet<string>): boolean =>
  !!shownOn && !shownOn.everywhere && !shownOn.pages && !drafts.some(({ id, kind }) => kind !== 'part' && going?.has(id));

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
  new Set(drafts.filter((draft) => draft.ready && !draft.unreadBy && isNew(draft, left)).map((draft) => draft.id));

/** What is still to look at in a draft when these go out. Visitors of a live page have seen the rest. */
export const openIn = ({ id, findings, ready }: NamedDraft, going: ReadonlySet<string>): Finding[] =>
  findings.filter((f) => !f.known && (going.has(id) ? !f.drafts?.some((other) => going.has(other)) : !ready && keepsBack(f)));
const keepsBack = ({ level, code }: Finding) => level === 'stop' || ['sample_address', 'sample_fact'].includes(code);

/** The worst that is open in the drafts that are chosen: something the server refuses, or something visitors would notice. */
export function worstOf(drafts: NamedDraft[], chosen: ReadonlySet<string>): 'stop' | 'warn' | undefined {
  const levels = drafts.filter(({ id }) => chosen.has(id)).flatMap((draft) => openIn(draft, chosen).map((f) => f.level));
  return levels.includes('stop') ? 'stop' : levels.includes('warn') ? 'warn' : undefined;
}

/** Whether the button publishes without a question. */
export const goesAtOnce = ({ atOnce, drafts }: Checks) => atOnce && !asks(drafts);

/** The same for whoever has just approved the draft: what others wrote in it was read. */
export const approvedGoes = (checks: Checks) =>
  checks.standing.public && !checks.review && !checks.plan && !checks.release && !checks.waiting.some(({ agent }) => agent)
  && !checks.findings.some(({ level, known }) => level === 'stop' || (level === 'warn' && !known)) && !asks(checks.drafts);

/** The same for a draft that says again what was online a moment ago. Whatever there is to look at, visitors have read it. */
export const goesBack = ({ standing, review, plan, release, waiting, findings }: Checks) =>
  standing.public && !review && !plan && !release && !waiting.length && !findings.some(({ level }) => level === 'stop');

/** "Still our suggestions: 2 texts · 1 older problem on this page". Words of the example are no problem of their own. */
export function olderText(older: readonly Finding[]): string {
  const rest = older.filter(({ samples }) => !samples).length;
  return [...older.filter(({ samples }) => samples).map(({ message }) => message.replace(/\.$/, '')), rest && t('publish.problems.older', { count: rest })].filter(Boolean).join(' · ');
}

/** What the panel shows. What visitors see already is not asked about again, and what a chosen draft settles is not said. */
export function sorted({ findings }: Pick<Checks, 'findings'>, chosen: ReadonlySet<string> = new Set(), written: (finding: Finding) => boolean = () => true) {
  // A list with nothing in it is not on the page yet, and no link of its entries either: only one that somebody wrote.
  const lists = findings.filter((f) => f.code === 'list_drafts').flatMap((f) => f.drafts ?? []);
  const unlisted = (f: Finding) => f.code !== 'link_draft' || written(f) || !f.drafts?.some((id) => lists.includes(id));
  const open = findings.filter((f) => !f.known && !f.drafts?.some((id) => chosen.has(id)) && unlisted(f));
  return {
    stop: open.filter((f) => f.level === 'stop'),
    look: open.filter((f) => f.level === 'warn'),
    notes: open.filter((f) => f.level === 'note'),
    older: findings.filter((f) => f.known && f.level === 'warn'),
  };
}
