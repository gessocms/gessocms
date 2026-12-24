import { t } from '../words';

/** Words for screens that sign out sessions. Apps and keys of a person can go with them. */
/** The AI apps and keys of a person: those that work, and those that stopped because the role needs two-step sign-in. */
export interface Has { connections?: number; stoppedConnections?: number }

const some = (count: number) => count === 1 ? t('connect.ending.1_ai_app_or_key') : t('connect.ending.ai_apps_and_keys', { count });
export const total = (has: Has): number => (has.connections ?? 0) + (has.stoppedConnections ?? 0);
export const ending = {
  label: (has: Has) => t('connect.ending.also_disconnect_my', { has: some(total(has)) }),
  /** For lists, where it is not said yet what the box goes with. */
  withPasskey: (has: Has) => t('connect.ending.when_i_remove_a_passkey', { has: some(total(has)) }),
  withSession: (has: Has) => t('connect.ending.when_i_sign_out_a', { has: some(total(has)) }),
  /** `turningOn`: this step turns on what the stopped ones wait for. */
  hint: ({ connections: works = 0, stoppedConnections: stopped = 0 }: Has, turningOn?: boolean) => [
    works && t('connect.ending.they_have_access_of_their'),
    stopped && t('connect.ending.stopped_because_your_role_needs', { value: works ? t('connect.ending.of_them', { stopped }) : some(stopped) }) + (turningOn
      ? t('connect.ending.they_work_again_once_it')
      : t('connect.ending.connect_them_again_to_use')),
  ].filter(Boolean).join(' '),
  /** Added to the question before a passkey goes or sessions end. */
  question: (has: Has, end: boolean) => !total(has) ? ''
    : end ? t('connect.ending.your_will_be_disconnected_too', { has: some(total(has)) })
    : has.connections ? t('connect.ending.your_will_keep_access', { connections: some(has.connections) }) : '',
  /** Added to the answer afterwards. */
  done: (has: Has, end: boolean) => !total(has) || !end ? '' : t('connect.ending.your_disconnected', { has: some(total(has)), value: total(has) === 1 ? t('connect.ending.was') : t('connect.ending.were') }),
};
