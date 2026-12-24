/** What just went online, for the card that says so and offers the way back. */
import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import type { NamedDraft } from './checks';
import type { Done, Subject } from './subject';

export interface Went {
  what: 'online' | 'offline' | 'back' | 'planned' | 'draft';
  /** What became of the draft, when that is all that happened. */
  said?: { title: string; line: string };
  /** Takes it back, as long as nothing was written since. */
  undo?: () => void;
  /** When it goes online by itself. */
  at?: string;
  subject: Subject;
  /** Absent for what has not happened yet. */
  done?: Done;
  /** Names what visitors saw before as well: our words that are left, and older problems. */
  older?: string;
  /** The menu leads there from now on. */
  menu?: boolean;
  /** A shared part that no page shows to visitors yet. */
  unseen?: boolean;
  /** Opens the list of them. */
  look?: () => void;
  /** The page that lists it, when the menu did not lead there. */
  list?: string;
  /** Shared parts on it with something that visitors do not see yet. */
  parts?: Pick<NamedDraft, 'id' | 'title'>[];
  /** What was planned before, and whether it is again. */
  plan?: { publishAt: string; again: boolean } | null;
  /** Somebody else has the newer version already. */
  noticesLeft?: boolean;
}

let current: Went | undefined;
/** What went online last. The way back stays in the menu of the page after the card is gone. */
let last: Went | undefined;
const watchers = new Set<() => void>();

export function tell(went: Went | undefined): void {
  current = went;
  if (went) last = went.what === 'online' && went.done?.canPutBack ? went : undefined;
  // The menu around the page on the canvas may have a new entry, or one less.
  if (went?.done) globalThis.dispatchEvent?.(new Event('gesso:went'));
  watchers.forEach((watcher) => watcher());
}

/** The card that shows now. */
export const showing = (): Went | undefined => current;

function useNews<T>(read: () => T): T {
  const [, draw] = useState(0);
  useEffect(() => {
    const update = () => draw((n) => n + 1);
    watchers.add(update);
    update();
    return () => void watchers.delete(update);
  }, []);
  return read();
}

export const useWent = (): Went | undefined => useNews(() => current);
/** What can be put back on this page or post. */
export const useOlder = (id?: string): Went | undefined => useNews(() => (last?.subject.id === id ? last : undefined));

/** The shared parts among the drafts that did not go out too. */
export const partsLeft = (drafts: NamedDraft[], gone?: ReadonlySet<string>) =>
  drafts.filter(({ id, kind }) => kind === 'part' && !gone?.has(id));

/** Put the version from before this one back online. The draft stays as it is. */
export async function putBack({ subject, done }: Went): Promise<void> {
  const back = await request<Done & Pick<Went, 'plan' | 'noticesLeft'>>(`/${subject.kind}s/${encodeURIComponent(subject.id)}/put-back`, {
    method: 'POST',
    body: { version: done?.version ?? undefined },
  });
  tell({ what: 'back', subject, done: back, noticesLeft: back.noticesLeft, plan: back.plan });
  // The draft is ahead of what visitors see again.
  await subject.refresh().catch(() => {});
}
