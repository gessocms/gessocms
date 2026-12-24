import { useState } from 'preact/hooks';
import { call, Explained, logoutOthers } from './api';
import type { AccountInfo } from './Devices';
import { DEVICES } from './sessionsWords';

const date = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

interface Props { user: AccountInfo; refresh: () => Promise<void>; back: () => void }

/** Everywhere this account is signed in. */
export function Sessions({ user, refresh, back }: Props) {
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const run = async (question: string, action: () => Promise<unknown>, message?: string) => {
    if (busy || !confirm(question)) return;
    setBusy(true);
    setNotice('');
    setError('');
    try {
      await action();
      if (message === undefined) return location.assign('/editor/');
      setNotice(message);
      await refresh().catch(() => setError(DEVICES.stale));
    } catch (e) {
      setError(e instanceof Explained ? e.message : DEVICES.failed);
    } finally {
      setBusy(false);
    }
  };
  return <section class="access-panel">
    <h3>{DEVICES.title}</h3>
    <p>{DEVICES.intro}</p>
    {user.devices.map((d) => <div class="access-row" key={d.id}>
      <strong>{d.label}</strong>
      {d.current && <em>{DEVICES.current}</em>}
      <small>
        {d.current ? DEVICES.usedNow : `${DEVICES.used} ${date(d.seen ?? d.created)}`}<br />
        {DEVICES.signedIn[d.method ?? ''] ?? DEVICES.signedIn['']} {date(d.created)}<br />
        {DEVICES.ends} {date(d.expires)}
      </small>
      {!d.current && <div><button class="danger" disabled={busy} onClick={() =>
        void run(DEVICES.confirmOne(d.label), () => call('/devices/revoke', { id: d.id }), DEVICES.oneEnded)
      }>{DEVICES.signOut}</button></div>}
    </div>)}
    {user.devices.length > 1 && <button disabled={busy} onClick={() =>
      void run(DEVICES.confirmOthers, logoutOthers, DEVICES.othersEnded)}>{DEVICES.others}</button>}
    <button class="secondary" disabled={busy} onClick={() =>
      void run(DEVICES.confirmEverywhere, () => call('/logout/everywhere', {}))}>{DEVICES.everywhere}</button>
    {notice && <p role="status">{notice}</p>}
    {error && <p role="alert">{error}</p>}
    <button class="secondary" disabled={busy} onClick={back}>{DEVICES.back}</button>
  </section>;
}
