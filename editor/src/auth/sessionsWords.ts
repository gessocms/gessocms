import { t } from '../words';

/** Every text about the devices of an account and new browsers. */

export const DEVICES = {
  title: t('auth.sessionsWords.devices'),
  intro: t('auth.sessionsWords.everywhere_you_are_signed_in'),
  current: t('auth.sessionsWords.this_session'),
  signedIn: { '': t('auth.sessionsWords.signed_in'), password: t('auth.sessionsWords.signed_in_with_a_password'), passkey: t('auth.sessionsWords.signed_in_with_a_passkey'), sso: t('auth.sessionsWords.signed_in_with_your_identity') } as Record<string, string>,
  used: t('auth.sessionsWords.last_used'),
  usedNow: t('auth.sessionsWords.in_use_now'),
  ends: t('auth.sessionsWords.ends_on'),
  signOut: t('auth.sessionsWords.sign_out_session'),
  confirmOne: (label: string) => t('auth.sessionsWords.sign_out_this_session_on', { label }),
  others: t('auth.sessionsWords.sign_out_other_sessions'),
  confirmOthers: t('auth.sessionsWords.sign_out_every_other_session'),
  everywhere: t('auth.sessionsWords.sign_out_everywhere'),
  confirmEverywhere: t('auth.sessionsWords.sign_out_everywhere_here_too'),
  oneEnded: t('auth.sessionsWords.session_signed_out'),
  othersEnded: t('auth.sessionsWords.other_sessions_signed_out'),
  failed: t('auth.sessionsWords.couldnt_save_the_change_check'),
  stale: t('auth.sessionsWords.reopen_your_account_to_refresh'),
  back: t('auth.sessionsWords.back_to_account'),
};

export const NEW_BROWSER = {
  label: t('auth.sessionsWords.notice'),
  ask: (label: string, at: string) => t('auth.sessionsWords.your_account_was_used_in', { label, at }),
  mine: t('auth.sessionsWords.yes_it_was_me'),
  notMine: t('auth.sessionsWords.no_sign_it_out'),
  ended: t('auth.sessionsWords.it_is_signed_out_and'),
  close: t('auth.sessionsWords.close'),
  failed: t('auth.sessionsWords.that_didnt_work_try_again'),
};
