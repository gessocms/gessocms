import { useEffect, useState } from 'preact/hooks';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { assertion } from './api';
import { takeReason } from './reason';
import { messageFrom, Refused, send } from './send';
import { reasonText, SSO } from './ssoWords';
import './sso.css';

export interface Offer { label: string; required: boolean }

/** Leave for the provider. The page goes away when this works. */
async function leave(path: '/sso/begin' | '/sso/connect', body: object) {
  const { url } = await send(path, 'POST', SSO.cannotStart, body);
  if (typeof url !== 'string' || !/^https?:\/\//.test(url)) throw new Refused(SSO.cannotStart, 0, '');
  location.assign(url);
}

interface PanelProps {
  offer: Offer;
  invite: string | null;
  resetKey: string;
  /** Signed in with it already, but without a second step. */
  again?: boolean;
  /** There is another way in, behind a button. */
  other?: () => void;
  refused: () => void;
}

/** On the sign-in page, for an invitation and for a reset link. */
export function SsoPanel({ offer, invite, resetKey, again, other, refused }: PanelProps) {
  const it = offer.label;
  const [reason] = useState(takeReason);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(reason && reason !== 'connected' ? reasonText(reason, it) : '');
  useEffect(() => { if (error) refused(); }, []);
  // The browser's Back button shows this page as it was left.
  useEffect(() => {
    const shown = () => setBusy(false);
    addEventListener('pageshow', shown);
    return () => removeEventListener('pageshow', shown);
  }, []);
  const go = async () => {
    setBusy(true);
    setError('');
    try {
      await leave('/sso/begin', again ? { again } : invite ? { invite } : resetKey ? { reset: resetKey } : {});
    } catch (e) {
      setBusy(false);
      refused();
      setError(messageFrom(e, SSO.cannotStart));
    }
  };
  return <div class="sso">
    {again ? <p>{SSO.again(it)}</p> : offer.required && <p>{(invite ? SSO.requiredJoin : resetKey ? SSO.requiredReset : SSO.requiredIntro)(it)}</p>}
    {error && <p role="alert">{error}</p>}
    <button type="button" class={offer.required ? '' : 'secondary'} disabled={busy} onClick={() => void go()}>
      {busy ? SSO.leaving : (invite ? SSO.join : resetKey && !offer.required ? SSO.reset : SSO.signIn)(it)}
    </button>
    {resetKey && !offer.required && <small>{SSO.resetHint}</small>}
    {other && <button type="button" class="secondary" disabled={busy} onClick={other}>{resetKey ? SSO.otherReset : SSO.other}</button>}
    {!offer.required && <p class="sso-or" aria-hidden="true">{SSO.or}</p>}
  </div>;
}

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
    {!mine ? !error && <p role="status">{SSO.loading}</p> : mine.connected ? <>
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
    {error && <p role="alert">{error}</p>}
    {errors.rest()}
    {error && !mine && <button disabled={busy} onClick={() => void load()}>{SSO.tryAgain}</button>}
    <button class="secondary" disabled={busy} onClick={back}>{SSO.back}</button>
  </section>;
}
