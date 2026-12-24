import { useState } from 'preact/hooks';
import { EndConnections } from '../connect/EndConnections';
import { ending, total } from '../connect/ending';
import { call, Explained, logoutOthers } from './api';
import type { AccountInfo } from './Devices';
import { DEVICES } from './sessionsWords';

const date = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

interface Props { user: AccountInfo; refresh: () => Promise<void>; back: () => void }

/** Everywhere this account is signed in. */
export function Sessions({ user, refresh, back }: Props) {
  const [busy, setBusy] = useState(false);
  /** Whether AI apps and keys go with the sessions. */
  const [end, setEnd] = useState(true);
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
  /** The question and the answer say what happens to the apps and keys, too. */
  const endSessions = (question: string, action: () => Promise<unknown>, message?: string) =>
    void run(question + ending.question(user, end), action, message && message + ending.done(user, end));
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
        endSessions(DEVICES.confirmOne(d.label), () => call('/devices/revoke', { id: d.id, endConnections: end }), DEVICES.oneEnded)
      }>{DEVICES.signOut}</button></div>}
    </div>)}
    <EndConnections label={ending.withSession} has={user} end={end} change={setEnd} disabled={busy} />
    {(user.devices.length > 1 || total(user) > 0) && <button disabled={busy} onClick={() =>
      endSessions(DEVICES.confirmOthers, () => logoutOthers(end), DEVICES.othersEnded)}>{DEVICES.others}</button>}
    <button class="secondary" disabled={busy} onClick={() =>
      endSessions(DEVICES.confirmEverywhere, () => call('/logout/everywhere', { endConnections: end }))}>{DEVICES.everywhere}</button>
    {notice && <p role="status">{notice}</p>}
    {error && <p role="alert">{error}</p>}
    <button class="secondary" disabled={busy} onClick={back}>{DEVICES.back}</button>
  </section>;
}
