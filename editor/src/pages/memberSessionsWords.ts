import { t } from '../words';

/** Every text about the sessions of a member, on the team screen. */

export const MEMBER = {
  signOut: t('pages.memberSessionsWords.sign_out_everywhere'),
  hint: (name: string) => t('pages.memberSessionsWords.lost_a_laptop_or_left', { name }),
  ended: (n: number) => (n ? `${n} ${n === 1 ? t('pages.memberSessionsWords.session') : t('pages.memberSessionsWords.sessions')} ended.` : t('pages.memberSessionsWords.there_was_no_session_to')),
  rules: t('pages.memberSessionsWords.sessions_and_identity_provider'),
  reset: (name: string) => t('pages.memberSessionsWords.make_a_one_time_link', { name }),
  /** A password alone opens nothing while the provider is required. */
  resetWith: (name: string, it: string) => t('pages.memberSessionsWords.make_a_one_time_link_2', { name, it }),
  remove: (name: string) => t('pages.memberSessionsWords.permanently_remove_and_their_sign', { name }),
  keptOut: t('pages.memberSessionsWords.they_stay_out_also_with'),
  /** There is nothing to compare somebody at a provider with. */
  unknown: t('pages.memberSessionsWords.gesso_has_no_email_address'),
  /** Said before the removal: afterwards that way is still open. */
  borrowed: (name: string, other: string) => t('pages.memberSessionsWords.the_sign_in_has_or', { name, other, name2: name, other2: other }),
  shared: (name: string, other: string) => t('pages.memberSessionsWords.has_the_same_email_address', { other, name }),
  open: t('pages.memberSessionsWords.open_invitations_and_reset_links'),
  /** On the row of whoever it lets in. Without a name it was made on the server. */
  link: (r: OpenReset, until: string) => t('pages.memberSessionsWords.open_reset_link_expires', { value: r.by ? ' by ' + r.by : t('pages.memberSessionsWords.made_on_the_server'), value2: r.removesTwoFactor ? t('pages.memberSessionsWords.also_turns_off_two_step') : '', until }),
  endLink: t('pages.memberSessionsWords.end_link'),
  endLinkOf: (name: string) => t('pages.memberSessionsWords.end_the_reset_link_of') + name,
  linkGone: t('pages.memberSessionsWords.whoever_has_the_link_cannot'),
  linkEnded: t('pages.memberSessionsWords.reset_link_ended'),
  byGroup: t('pages.memberSessionsWords.their_role_comes_from_a'),
  fromGroup: (role: string) => t('pages.memberSessionsWords.by_group', { role }),
  failed: t('pages.memberSessionsWords.couldnt_load_this_try_again'),
};

/** Another member with an ID or address of this one. */
/** A link that opens the account of a member. */
export interface OpenReset { by: string | null; removesTwoFactor: boolean; expiresAt: number }

export interface Tie { name: string; how: string }

/** What an owner reads before somebody is removed. */
export const removal = (m: { name: string; email?: string | null; hasAddress?: boolean; ties?: Tie[] }, openLinks: boolean) =>
  [MEMBER.remove(m.name), MEMBER.keptOut, !m.email && !m.hasAddress && MEMBER.unknown,
    ...(m.ties ?? []).map((t) => (t.how === 'account' ? MEMBER.borrowed : MEMBER.shared)(m.name, t.name)), openLinks && MEMBER.open].filter(Boolean).join(' ');
