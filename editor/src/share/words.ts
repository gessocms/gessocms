/** Every word of the dialog that hands out preview links. */
import type { PreviewLink } from './api';
import { SHARE } from './open';

const day = (at: number) => new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'long', year: 'numeric' });

const moment = (at: number) =>
  new Date(at).toLocaleString(undefined, { day: 'numeric', month: 'long', year: 'numeric', hour: 'numeric', minute: '2-digit' });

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
  note: 'Who is it for?',
  noteHint: 'Optional. Only your team sees this, to tell links apart.',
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
  withdrawNamed: (link: PreviewLink) => `Withdraw the link ${link.note ? 'for ' + link.note : 'of ' + (link.by || 'a former member')} from ${moment(link.createdAt)}`,
  sure: 'Withdraw this link? It stops working at once for everyone who has it.',
  keep: 'Keep it',
  /** `first` when nobody else had withdrawn it already. */
  done: (first: boolean, along: boolean) =>
    first ? (along ? 'Link withdrawn and its comments deleted.' : 'Link withdrawn.')
      : 'This link was already withdrawn.' + (along ? ' Comments that are left can be deleted in the draft.' : ''),
  along: (n: number) => (n === 1 ? 'Also delete the conversation that guests began with it' : `Also delete the ${n} conversations that guests began with it`),
  alongHint: 'With every answer in them, for good.',
  stay: 'What guests wrote stays in the comments.',
  for: 'For',
  fresh: 'Just made.',
  all: 'Preview links',
  allIntro: 'Everyone with one of these links can see drafts without an account. Make a link from the menu of a page or an item.',
  wholeSite: 'The whole site, with every draft',
  untitled: 'Untitled',
  scope: (link: PreviewLink, noun: string) => (link.whole ? 'Whole site' : `This ${noun}`),
  state: (link: PreviewLink) =>
    link.hidden && link.works ? 'Shows nothing: the draft is in the trash or has no address'
      : link.works ? `Works until ${day(link.expiresAt)}`
      : link.expiresAt <= Date.now() ? `Ran out on ${day(link.expiresAt)}`
        : 'Does not work: its maker may not share any more',
  extras: (link: PreviewLink) => [link.password && 'password', link.comments && 'comments'].filter(Boolean).join(', '),
  by: (link: PreviewLink) => `By ${link.by || 'a former member'}, ${moment(link.createdAt)}`,
};
