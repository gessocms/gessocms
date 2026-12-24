/** What the server says about a draft before it goes live. */
import { request } from '../api/request';
import { stored, store } from '../collections/remember';
import type { Standing } from '../state/types';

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
}

/** A draft that can go out in the same step. */
export interface NamedDraft {
  id: string;
  title: string;
  kind: 'item' | 'template' | 'page' | 'part';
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
  /** The agent that wrote it, while nobody has read it. It is never chosen beforehand. */
  unreadBy?: string;
  /** When it goes live by itself. */
  scheduled_for?: string;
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

export interface Checks {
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
  /** Somebody else has to approve it first. */
  review: boolean;
  /** Whether the menu leads there. `null`: it cannot be put there with this. */
  menu: boolean | null;
  /** Where visitors see this shared part. `null` for everything else. */
  shownOn?: { pages: number; everywhere: boolean } | null;
  /** Public, nothing new to look at, and only what this person wrote or kept. */
  atOnce: boolean;
}

export const checksOf = (kind: 'page' | 'item', id: string, signal?: AbortSignal) =>
  request<Checks>(`/${kind}s/${encodeURIComponent(id)}/checks`, { signal });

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

/** What is still to look at in a draft when these go out. */
export const openIn = ({ id, findings, ready }: NamedDraft, going: ReadonlySet<string>): Finding[] =>
  findings.filter((f) => (going.has(id) ? !f.drafts?.some((other) => going.has(other)) : !ready && keepsBack(f)));
const keepsBack = ({ level, code }: Finding) => level === 'stop' || ['sample_address', 'sample_fact'].includes(code);

/** The worst that is open in the drafts that are chosen: something the server refuses, or something visitors would notice. */
export function worstOf(drafts: NamedDraft[], chosen: ReadonlySet<string>): 'stop' | 'warn' | undefined {
  const levels = drafts.filter(({ id }) => chosen.has(id)).flatMap((draft) => openIn(draft, chosen).map((f) => f.level));
  return levels.includes('stop') ? 'stop' : levels.includes('warn') ? 'warn' : undefined;
}

/** Said by the list of drafts, in better words. */
export const LISTED = ['reference_draft', 'template_draft', 'link_draft', 'list_drafts', 'part_draft'];

/** Whether the button publishes without a question. */
export const goesAtOnce = ({ atOnce, drafts }: Checks) => atOnce && !asks(drafts);

/** What the panel shows. What visitors see already is not asked about again. */
export function sorted({ findings, drafts }: Pick<Checks, 'findings' | 'drafts'>) {
  const said = drafts.length ? LISTED : [];
  const open = findings.filter((f) => !f.known && !said.includes(f.code));
  return {
    stop: open.filter((f) => f.level === 'stop'),
    look: open.filter((f) => f.level === 'warn'),
    notes: open.filter((f) => f.level === 'note'),
    older: findings.filter((f) => f.known && f.level === 'warn'),
  };
}
