import { useEffect, useState } from 'preact/hooks';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, Problem } from '../ui/loaded';
import { assertion } from './api';
import { messageFrom, Refused, send } from './send';
import { leave } from './SsoPanel';
import { SSO } from './ssoWords';

export { SsoPanel, type Offer } from './SsoPanel';

interface Mine {
  provider: string | null;
  connected?: boolean;
  email?: string | null;
  password?: boolean;
  passkeys?: boolean;
  canDisconnect?: boolean;
}

/** In the account settings: connect the provider, or let it go. */
export function SsoAccount({ back }: { back: () => void }) {
  const [mine, setMine] = useState<Mine>();
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const errors = useFieldErrors();
  const load = async () => {
    setError('');
    try {
      setMine((await send('/sso/mine', 'GET', SSO.loadFailed)) as unknown as Mine);
    } catch {
      setError(SSO.loadFailed);
    }
  };
  useEffect(() => void load(), []);
  const it = mine?.provider ?? SSO.someProvider;

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    setNotice('');
    setError('');
    errors.clear();
    try {
      await action();
    } catch (e) {
      if (e instanceof Refused && e.status === 401 && mine?.password && password) errors.fail(fieldProblem('current', SSO.wrongPassword));
      else if (e instanceof DOMException) setError(SSO.canceledPasskey);
      else setError(messageFrom(e, SSO.failed));
    } finally {
      setBusy(false);
    }
  };

  return <section class="access-panel">
    <h3>{SSO.accountTitle(it)}</h3>
    {!mine ? (error ? <LoadError retry={() => void load()}>{SSO.loadFailed}</LoadError> : <Skeleton label={SSO.loading} />) : mine.connected ? <>
      <p>{mine.email ? SSO.connectedAs(mine.email) : SSO.connected}{!mine.canDisconnect && ' ' + SSO.onlyWay}</p>
      {mine.canDisconnect && <button class="secondary" disabled={busy} onClick={() => {
        if (confirm(SSO.confirmDisconnect(it))) void run(async () => {
          await send('/sso/disconnect', 'POST', SSO.failed, {});
          await load();
          setNotice(SSO.disconnected);
        });
      }}>{SSO.disconnect}</button>}
    </> : mine.provider && <form onSubmit={(e) => {
      e.preventDefault();
      void run(async () => leave('/sso/connect', password
        ? { currentPassword: password } : { assertion: await assertion('/password/begin') }));
    }}>
      <p>{SSO.notConnected(it)}</p>
      {mine.password && <>
        <label>{SSO.confirmPassword}
          <input type="password" autoComplete="current-password" value={password} required={!mine.passkeys} disabled={busy}
            onInput={(e) => { setPassword(e.currentTarget.value); errors.clear(); }} {...errors.at('current')} />
        </label>
        {errors.note('current')}
      </>}
      <button type="submit" disabled={busy || (!password && !mine.passkeys)}>
        {busy ? SSO.leaving : password || !mine.passkeys ? SSO.connect : SSO.connectPasskey}
      </button>
    </form>}
    {notice && <p role="status">{notice}</p>}
    {mine && error && <Problem>{error}</Problem>}
    {errors.rest()}
    <button class="secondary" disabled={busy} onClick={back}>{SSO.back}</button>
  </section>;
}
