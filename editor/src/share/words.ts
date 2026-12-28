/** Every word of the dialog that hands out preview links. */
import type { PreviewLink } from './api';
import { SHARE } from './open';
import { readable, shortDay } from '../ui/time';
import { t } from '../words';

export const WORDS = {
  title: SHARE,
  intro: (noun: string) => t('share.words.anyone_with_the_link_sees', { noun }),
  what: t('share.words.what_it_shows'),
  one: (noun: string) => t('share.words.only_this', { noun }),
  oneHint: t('share.words.lists_on_it_show_what'),
  whole: t('share.words.the_whole_site_with_every'),
  wholeHint: t('share.words.guests_can_follow_the_links'),
  time: t('share.words.works_for'),
  days: [[1, t('share.words.1_day')], [7, t('share.words.7_days')], [30, t('share.words.30_days')], [90, t('share.words.90_days')]] as const,
  password: t('share.words.password'),
  passwordHint: t('share.words.optional_at_least_8_characters'),
  note: t('share.words.who_is_it_for'),
  noteHint: t('share.words.optional_only_your_team_sees'),
  comments: t('share.words.guests_can_comment_with_their'),
  make: t('share.words.create_link'),
  making: t('share.words.creating'),
  notSaved: t('share.words.your_last_changes_are_not'),
  ready: t('share.words.the_link_is_ready'),
  readyHint: t('share.words.copy_it_now_gesso_does'),
  address: t('share.words.preview_link'),
  front: t('share.words.on_your_own_website'),
  here: t('share.words.in_gesso'),
  copy: t('share.words.copy_link'),
  copied: t('share.words.link_copied'),
  copyFailed: t('share.words.select_the_link_and_copy'),
  look: t('share.words.open_it'),
  given: t('share.words.links_to_this_draft'),
  loading: t('share.words.loading_links'),
  notLoaded: t('share.words.couldnt_load_the_links'),
  none: t('share.words.no_links_yet'),
  noPage: (noun: string) => t('share.words.this_has_no_page_of', { noun }),
  noPageWhole: t('share.words.you_can_still_share_the'),
  withdraw: t('share.words.withdraw'),
  withdrawNamed: (link: PreviewLink) => link.note ? t('share.words.withdraw_the_link_for', { note: link.note, createdAt: readable(link.createdAt) }) : t('share.words.withdraw_the_link_of', { by: link.by || t('share.words.a_former_member'), createdAt: readable(link.createdAt) }),
  sure: t('share.words.withdraw_this_link_it_stops'),
  keep: t('share.words.keep_it'),
  /** `first` when nobody else had withdrawn it already. */
  done: (first: boolean, along: boolean) =>
    first ? (along ? t('share.words.link_withdrawn_and_its_comments') : t('share.words.link_withdrawn'))
      : t('share.words.this_link_was_already_withdrawn') + (along ? t('share.words.comments_that_are_left_can') : ''),
  along: (n: number) => (n === 1 ? t('share.words.also_delete_the_conversation_that') : t('share.words.also_delete_the_conversations_that', { n })),
  alongHint: t('share.words.with_every_answer_in_them'),
  stay: t('share.words.what_guests_wrote_stays_in'),
  for: t('share.words.for'),
  fresh: t('share.words.just_made'),
  allIntro: t('share.words.everyone_with_one_of_these'),
  wholeSite: t('share.words.the_whole_site_with_every'),
  untitled: t('share.words.untitled'),
  scope: (link: PreviewLink, noun: string) => (link.whole ? t('share.words.whole_site') : t('share.words.this', { noun })),
  state: (link: PreviewLink) =>
    link.hidden && link.works ? t('share.words.shows_nothing_the_draft_is')
      : link.works ? t('share.words.works_until', { expiresAt: shortDay(link.expiresAt) })
      : link.expiresAt <= Date.now() ? t('share.words.ran_out_on', { expiresAt: shortDay(link.expiresAt) })
        : t('share.words.does_not_work_its_maker'),
  extras: (link: PreviewLink) => [link.password && t('share.words.with_password'), link.comments && t('share.words.with_comments')].filter(Boolean).join(', '),
  by: (link: PreviewLink) => t('share.words.by', { by: link.by || t('share.words.a_former_member'), createdAt: readable(link.createdAt) }),
};
