import { useEffect, useState } from 'preact/hooks';
import { GO, takeReason } from './reason';
import { messageFrom, Refused, send } from './send';
import { reasonText, SSO } from './ssoWords';
import './sso.css';

export interface Offer { label: string; required: boolean }

/** Leave for the provider. The page goes away when this works. */
export async function leave(path: '/sso/begin' | '/sso/connect', body: object) {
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
  const [error, setError] = useState(reason && reason !== 'connected' && reason !== GO ? reasonText(reason, it) : '');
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
  // The link of somebody who is signed in there already. Not for a link with a key: that is a choice to make here.
  useEffect(() => { if (reason === GO && !invite && !resetKey) void go(); }, []);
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
