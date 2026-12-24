/** Every word of the dialog that hands out preview links. */
import type { PreviewLink } from './api';
import { SHARE } from './open';

const day = (at: number) => new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'long', year: 'numeric' });

export const WORDS = {
  title: SHARE,
  intro: (noun: string) => `Anyone with the link sees today’s draft of this ${noun}, without an account. Search engines do not list it.`,
  what: 'What it shows',
  one: (noun: string) => `Only this ${noun}`,
  oneHint: 'Lists on it show what is live, not other drafts.',
  whole: 'The whole site, with every draft',
  wholeHint: 'Guests can follow the links and look around.',
  time: 'Works for',
  days: [[1, '1 day'], [7, '7 days'], [30, '30 days'], [90, '90 days']] as const,
  password: 'Password',
  passwordHint: 'Optional, at least 8 characters. Send it separately from the link.',
  comments: 'Guests can comment, with their name',
  make: 'Create link',
  making: 'Creating…',
  notSaved: 'Your last changes are not saved yet, so the link would not show them. Try again in a moment.',
  ready: 'The link is ready',
  readyHint: 'Copy it now. Gesso does not show it again.',
  address: 'Preview link',
  copy: 'Copy link',
  copied: 'Link copied.',
  copyFailed: 'Select the link and copy it.',
  look: 'Open it',
  given: 'Links to this draft',
  loading: 'Loading links…',
  none: 'No links yet.',
  noPage: (noun: string) => `This ${noun} has no page of its own, so there is nothing to show.`,
  noPageWhole: 'You can still share the whole site.',
  withdraw: 'Withdraw',
  withdrawNamed: (link: PreviewLink) => `Withdraw the link of ${link.by || 'a former member'} from ${day(link.createdAt)}`,
  sure: 'Withdraw this link? It stops working at once for everyone who has it.',
  keep: 'Keep it',
  withdrawn: 'Link withdrawn.',
  scope: (link: PreviewLink, noun: string) => (link.whole ? 'Whole site' : `This ${noun}`),
  state: (link: PreviewLink) =>
    link.works ? `Works until ${day(link.expiresAt)}`
      : link.expiresAt <= Date.now() ? `Ran out on ${day(link.expiresAt)}`
        : 'Does not work: its maker may not share any more',
  extras: (link: PreviewLink) => [link.password && 'password', link.comments && 'comments'].filter(Boolean).join(', '),
  by: (link: PreviewLink) => `By ${link.by || 'a former member'}, ${day(link.createdAt)}`,
};
