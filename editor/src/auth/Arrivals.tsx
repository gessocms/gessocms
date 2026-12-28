import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { isRecord } from './webauthn';
import { GO, takeReason } from './reason';
import { messageFrom, send } from './send';
import { NEW_BROWSER } from './sessionsWords';
import { reasonText, SSO } from './ssoWords';
import { Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import './arrivals.css';
import { t } from '../words';

interface Stranger { id: string; label: string; at: number }

const isStranger = (v: unknown): v is Stranger =>
  isRecord(v) && typeof v.id === 'string' && typeof v.label === 'string' && typeof v.at === 'number';

/** What has to be said once after signing in, on top of whatever screen is open. */
export function Arrivals({ reason, provider, asked }: { reason: string; provider: string; asked: boolean }) {
  const it = provider || SSO.someProvider;
  const [said, setSaid] = useState(!reason || reason === GO ? '' : reason === 'connected' ? SSO.nowConnected(it) : reasonText(reason, it));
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

interface Visit { until: number; look: boolean }
interface Closed { readOnly: boolean; offline: boolean; message: string }

/** What is different for now: somebody is here to help for a while, or the site is closed. */
export function ForNow({ visit, closed }: { visit?: Visit; closed?: Closed }) {
  const [hidden, hide] = useState(false);
  const [error, setError] = useState('');
  if (hidden || (!visit && !closed)) return null;
  return <section class="for-now" aria-label={t('auth.Arrivals.for_now')}>
    <div>
      {visit && <p>{visit.look ? t('auth.Arrivals.you_are_here_to_help_2', { until: readable(visit.until) })
        : t('auth.Arrivals.you_are_here_to_help_3', { until: readable(visit.until) })}</p>}
      {closed && <p>{closed.readOnly && t('auth.Arrivals.nobody_can_change_anything_right_2')} {closed.offline && t('auth.Arrivals.visitors_see_a_notice_instead_2')} {closed.message}</p>}
      {error && <Problem>{error}</Problem>}
    </div>
    {visit && <button onClick={() => void send('/logout', 'POST', t('auth.Arrivals.couldnt_end_the_visit_try'), {}).then(() => location.assign('/editor/'), (e) => setError(messageFrom(e, '')))}>{t('auth.Arrivals.end_the_visit')}</button>}
    <button onClick={() => hide(true)}>{NEW_BROWSER.close}</button>
  </section>;
}

/** Show it beside the editor, which knows nothing about it. */
export function showArrivals(status: Record<string, unknown>) {
  const place = document.body.appendChild(document.createElement('div'));
  const provider = isRecord(status.sso) && typeof status.sso.label === 'string' ? status.sso.label : '';
  const visit = isRecord(status.visit) ? status.visit as unknown as Visit : undefined;
  const closed = isRecord(status.switch) ? status.switch as unknown as Closed : undefined;
  render(<><ForNow visit={visit} closed={closed} /><Arrivals reason={takeReason()} provider={provider} asked={status.newBrowser === true} /></>, place);
}
