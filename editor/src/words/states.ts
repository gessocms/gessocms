/** Where a page or a post stands, in words. Change them here. */
export const states = {
  draft: 'Draft',
  live: 'Live',
  /** Live, and the draft says something else. */
  changes: 'Changes not published',
  planned: (when: string) => `Scheduled: ${when}`,
  changesPlanned: (when: string) => `Changes go online ${when}`,
  trashed: 'In the trash',
  review: {
    in_review: 'Waiting for review',
    changes_requested: 'Changes asked for',
    approved: 'Approved',
  },
  unread: (agent: string) => `Made by ${agent}, not read yet`,
  /** When a filter finds nothing. */
  none: {
    draft: (one: string) => `No ${one} is a draft.`,
    live: (one: string) => `No ${one} is live.`,
    changed: (one: string) => `No live ${one} has changes that are not published.`,
    scheduled: (one: string) => `No ${one} is scheduled.`,
    trashed: () => 'The trash is empty.',
  },
  /** Choices of a list. */
  filters: { '': 'All', draft: 'Drafts', live: 'Live', changed: 'Changes not published', scheduled: 'Scheduled', trashed: 'Trash' },
};
