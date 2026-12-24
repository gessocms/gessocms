/** What just went online, for the card that says so and offers the way back. */
import { useEffect, useState } from 'preact/hooks';
import { request } from '../api/request';
import type { NamedDraft } from './checks';
import type { Done, Subject } from './subject';

export interface Went {
  what: 'online' | 'offline' | 'back' | 'planned';
  /** When it goes online by itself. */
  at?: string;
  subject: Subject;
  /** Absent for what has not happened yet. */
  done?: Done;
  /** Problems that visitors saw before as well. */
  older?: number;
  /** Opens the list of them. */
  look?: () => void;
  /** A list that went online with it, and that the menu does not lead to. */
  list?: string;
  /** Shared parts on it with something that visitors do not see yet. */
  parts?: Pick<NamedDraft, 'id' | 'title'>[];
  /** What was planned before, and whether it is again. */
  plan?: { publishAt: string; again: boolean } | null;
  /** Somebody else has the newer version already. */
  noticesLeft?: boolean;
}

let current: Went | undefined;
const watchers = new Set<() => void>();

export function tell(went: Went | undefined): void {
  current = went;
  watchers.forEach((watcher) => watcher());
}

export function useWent(): Went | undefined {
  const [went, set] = useState(current);
  useEffect(() => {
    const update = () => set(current);
    watchers.add(update);
    update();
    return () => void watchers.delete(update);
  }, []);
  return went;
}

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
