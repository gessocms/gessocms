import { t } from '../words';

/** Every text about signing in with an identity provider. */

/** What `?sso=` says after the way back from the provider. `it` is the provider's name. */
const REASONS: Record<string, (it: string) => string> = {
  again: (it) => t('auth.ssoWords.that_sign_in_had_expired', { it }),
  wait: () => t('auth.ssoWords.too_many_attempts_wait_a'),
  canceled: (it) => t('auth.ssoWords.didnt_sign_you_in_try', { it }),
  unreachable: (it) => t('auth.ssoWords.didnt_answer_try_again_in', { it }),
  busy: () => t('auth.ssoWords.this_site_is_still_looking'),
  failed: (it) => t('auth.ssoWords.gesso_couldnt_accept_the_answer', { it }),
  'no-account': (it) => t('auth.ssoWords.theres_no_account_here_for', { it }),
  'no-group': (it) => t('auth.ssoWords.none_of_your_groups_at', { it }),
  unconfirmed: (it) => t('auth.ssoWords.didnt_say_that_your_email', { it }),
  removed: () => t('auth.ssoWords.an_owner_of_this_site'),
  'known-address': (it) => t('auth.ssoWords.an_account_with_your_email', { it }),
  invite: () => t('auth.ssoWords.this_invitation_was_used_already'),
  reset: () => t('auth.ssoWords.this_reset_link_was_used'),
  'reset-app': () => t('auth.ssoWords.this_account_uses_an_authenticator'),
  'reset-password': () => t('auth.ssoWords.this_account_has_to_keep'),
  taken: (it) => t('auth.ssoWords.this_account_is_connected_to', { it }),
  'second-step': (it) => t('auth.ssoWords.your_role_needs_a_second', { it }),
};

export function reasonText(code: string, provider: string): string {
  return (Object.hasOwn(REASONS, code) ? REASONS[code] : REASONS.failed)(provider);
}

export const SSO = {
  someProvider: t('auth.ssoWords.the_provider'),
  signIn: (it: string) => t('auth.ssoWords.continue_with', { it }),
  join: (it: string) => t('auth.ssoWords.join_with', { it }),
  reset: (it: string) => t('auth.ssoWords.connect_instead', { it }),
  resetHint: t('auth.ssoWords.then_your_old_password_stops'),
  leaving: t('auth.ssoWords.opening'),
  other: t('auth.ssoWords.other_ways_to_sign_in'),
  otherReset: t('auth.ssoWords.choose_a_new_password'),
  requiredIntro: (it: string) => t('auth.ssoWords.people_on_this_site_sign', { it }),
  again: (it: string) => t('auth.ssoWords.sign_in_with_again_and', { it }),
  requiredJoin: (it: string) => t('auth.ssoWords.sign_in_with_to_accept', { it }),
  requiredReset: (it: string) => t('auth.ssoWords.your_link_is_ready_connect', { it }),
  or: 'or',
  cannotStart: t('auth.ssoWords.couldnt_open_the_sign_in'),
  accountTitle: (it: string) => t('auth.ssoWords.sign_in_with', { it }),
  connectedAs: (email: string) => t('auth.ssoWords.connected_as', { email }),
  connected: t('auth.ssoWords.connected'),
  notConnected: (it: string) => t('auth.ssoWords.connect_to_sign_in_with', { it }),
  onlyWay: t('auth.ssoWords.this_is_your_only_way'),
  confirmPassword: t('auth.ssoWords.current_password'),
  connect: t('auth.ssoWords.connect'),
  connectPasskey: t('auth.ssoWords.confirm_with_a_passkey_and'),
  disconnect: t('auth.ssoWords.disconnect'),
  confirmDisconnect: (it: string) => t('auth.ssoWords.disconnect_you_will_sign_in', { it }),
  disconnected: t('auth.ssoWords.disconnected'),
  wrongPassword: t('auth.ssoWords.that_password_is_not_correct'),
  canceledPasskey: t('auth.ssoWords.passkey_request_canceled_or_timed'),
  failed: t('auth.ssoWords.that_didnt_work_check_your'),
  loadFailed: t('auth.ssoWords.couldnt_load_this_try_again'),
  loading: t('auth.ssoWords.loading'),
  tryAgain: t('auth.ssoWords.try_again'),
  back: t('auth.ssoWords.back_to_account'),
  nowConnected: (it: string) => t('auth.ssoWords.connected_you_can_sign_in', { it }),
};
