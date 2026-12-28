import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { TabList } from '../ui/kit';
import './against.css';
import { t } from '../words';

/** An earlier version that somebody decided about, as the server keeps it. */
export interface Decided {
  by: string | null;
  /** It was this person. */
  you?: boolean;
  /** What they asked for. */
  note?: string;
  at: number;
}
/** What a draft is held beside: the version a reviewer saw who asked for changes, what is online, or what was approved. */
export type Side = 'looked' | 'live' | 'approved';

const nameOf = ({ by }: Decided) => by || t('pages.Changes.somebody');

/** The words that belong to each of them. */
export const wordsOf = (side: Side) => ({
  looked: { before: t('pages.Changes.then'), same: t('pages.Changes.nothing_since_then'), title: (count: number) => t('pages.Changes.since_then', { count }) },
  live: { before: t('versions.history.now'), same: t('versions.history.same'), title: (count: number) => t('versions.history.since', { count }) },
  approved: { before: t('pages.Changes.approved'), same: t('pages.Changes.nothing_was_changed_since_it'), title: (count: number) => t('versions.history.sinceApproval', { count }) },
})[side];

/** Choose what the draft is held beside. In a second round, what is new since the last look comes first, with what was asked for. */
export function Against({ live, looked, approved, children }: {
  live: boolean;
  looked?: Decided | null;
  approved?: Decided | null;
  children: (side: Side) => ComponentChildren;
}) {
  const [chosen, choose] = useState<Side>();
  const tabs: { id: Side; label: string }[] = [];
  if (looked) tabs.push({ id: 'looked', label: looked.you ? t('pages.Changes.since_your_last_look') : t('pages.Changes.since_somebody_looked', { by: nameOf(looked) }) });
  if (live || !approved) tabs.push({ id: 'live', label: t('pages.Changes.what_is_online') });
  if (approved) tabs.push({ id: 'approved', label: t('pages.Changes.what_approved', { by: nameOf(approved) }) });
  const open = tabs.find(({ id }) => id === chosen)?.id ?? tabs[0]!.id;
  const list = <>
    {open === 'looked' && looked?.note && <p class="changes-asked">
      {looked.you ? t('pages.Changes.you_asked') : t('pages.Changes.somebody_asked', { by: nameOf(looked) })} <q>{looked.note}</q>
    </p>}
    {children(open)}
  </>;
  return tabs.length > 1 ? <TabList label={t('pages.Changes.compare_the_draft_with')} open={open} onOpen={choose} tabs={tabs}>{list}</TabList> : list;
}
