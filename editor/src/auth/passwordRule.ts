import { t } from '../words';

/** What is wrong with a new password. The server has the same rule, in crates/gesso-server/src/auth. */
export function passwordProblem(password: string): string {
  if (!password.trim() || [...password].length < 15) return t('auth.passwordRule.short');
  return new TextEncoder().encode(password).length > 512 ? t('auth.passwordRule.long') : '';
}
