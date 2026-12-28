import { useEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { assertion, passwordStatus } from '../auth/api';
import { Refused } from '../auth/send';
import { Input } from '../ui/controls';
import { t } from '../words';

/** Shows that it is the owner who asks: with their password, or with a passkey. */
export function useProof() {
  const [has, setHas] = useState<{ enabled: boolean; passkeys: number }>();
  const [password, setPassword] = useState('');
  useEffect(() => void passwordStatus().then(setHas, () => setHas({ enabled: true, passkeys: 0 })), []);
  const passkey = !!has && has.passkeys > 0;
  const field = has?.enabled !== false && <label>{t('pages.Host.your_password')}
    <Input type="password" autocomplete="current-password" required={!passkey} value={password} onInput={(e) => setPassword(e.currentTarget.value)} />
    {passkey && <small>{t('pages.Host.or_leave_it_empty_and')}</small>}
  </label>;
  const prove = async () => (password ? { currentPassword: password } : { assertion: await assertion('/password/begin') });
  return { field, prove, forget: () => setPassword('') };
}

export const refusal = (cause: unknown) => cause instanceof DOMException ? t('pages.Host.the_passkey_request_was_canceled')
  // The sign-in still holds, or the workspace would have gone back to it.
  : 'status' in Object(cause) && (cause as Refused).status === 401 ? t('pages.Host.this_proof_was_not_right')
  : cause instanceof Refused ? cause.message : messageOf(cause);
