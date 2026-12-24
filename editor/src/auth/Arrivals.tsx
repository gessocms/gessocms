import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { isRecord } from './webauthn';
import { takeReason } from './reason';
import { messageFrom, send } from './send';
import { NEW_BROWSER } from './sessionsWords';
import { reasonText, SSO } from './ssoWords';
import { Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import './arrivals.css';

interface Stranger { id: string; label: string; at: number }

const isStranger = (v: unknown): v is Stranger =>
  isRecord(v) && typeof v.id === 'string' && typeof v.label === 'string' && typeof v.at === 'number';

/** What has to be said once after signing in, on top of whatever screen is open. */
export function Arrivals({ reason, provider, asked }: { reason: string; provider: string; asked: boolean }) {
  const it = provider || SSO.someProvider;
  const [said, setSaid] = useState(!reason ? '' : reason === 'connected' ? SSO.nowConnected(it) : reasonText(reason, it));
  const [found, setFound] = useState<Stranger[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => {
    if (!asked) return;
    // A question that does not load is asked again with the next page.
    void send('/browsers', 'GET', '').then(({ browsers }) => {
      if (Array.isArray(browsers)) setFound(browsers.filter(isStranger));
    }, () => {});
  }, [asked]);
  const [first] = found;

  const answer = async (mine: boolean) => {
    setBusy(true);
    setError('');
    try {
      await send('/browsers', 'POST', NEW_BROWSER.failed, { id: first.id, mine });
      setFound(found.slice(1));
      if (!mine) setSaid(NEW_BROWSER.ended);
    } catch (e) {
      setError(messageFrom(e, NEW_BROWSER.failed));
    } finally {
      setBusy(false);
    }
  };

  if (!said && !first) return null;
  return <section class="arrivals" aria-label={NEW_BROWSER.label}>
    {said ? <>
      <p role="status">{said}</p>
      <button onClick={() => setSaid('')}>{NEW_BROWSER.close}</button>
    </> : <>
      <p role="status">{NEW_BROWSER.ask(first.label, readable(first.at))}</p>
      <button disabled={busy} onClick={() => void answer(true)}>{NEW_BROWSER.mine}</button>
      <button class="danger" disabled={busy} onClick={() => void answer(false)}>{NEW_BROWSER.notMine}</button>
    </>}
    {error && <Problem>{error}</Problem>}
  </section>;
}

/** Show it beside the editor, which knows nothing about it. */
export function showArrivals(status: Record<string, unknown>) {
  const place = document.body.appendChild(document.createElement('div'));
  const provider = isRecord(status.sso) && typeof status.sso.label === 'string' ? status.sso.label : '';
  render(<Arrivals reason={takeReason()} provider={provider} asked={status.newBrowser === true} />, place);
}
