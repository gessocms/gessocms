import { useState } from 'preact/hooks';
import { EndConnections } from '../connect/EndConnections';
import { ending, total, type Has } from '../connect/ending';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { assertion, call, completeRegistration, enrollPasskey, logoutOthers, Explained, removeLastPasskey } from './api';

interface Item { id: string; label: string; created: number }
export interface AccountInfo extends Has {
  displayName: string;
  name: string;
  email?: string | null;
  role: string;
  passwordEnabled?: boolean;
  keys: (Item & { used: number | null })[];
  devices: (Item & { expires: number; current: boolean })[];
}

interface Props {
  view: 'profile' | 'keys' | 'devices';
  user: AccountInfo;
  refresh: () => Promise<void>;
  back: () => void;
}

const date = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

export function Devices({ view, user, refresh, back }: Props) {
  const [name, setName] = useState(view === 'profile' ? user.displayName : '');
  const [editing, setEditing] = useState<string | null>(null);
  const [currentPassword, setCurrentPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [end, setEnd] = useState(true);
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const saved = view === 'profile' ? user.displayName : user.keys.find(k => k.id === editing)?.label ?? '';
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved((view === 'profile' || editing !== null) && name.trim() !== saved);
  const run = async (action: () => Promise<unknown>, message: string) => {
    if (busy) return;
    setBusy(true);
    setNotice('');
    setError('');
    errors.clear();
    try {
      await action();
      setEditing(null);
      setNotice(message);
      try { await refresh(); } catch { setError('Reopen your account to refresh this list.'); }
    } catch (e) {
      if (e instanceof Explained) setError(e.message);
      else if (e instanceof DOMException && e.name === 'InvalidStateError') setError('This provider already has a passkey. Choose a different device or provider.');
      else if (e instanceof DOMException && e.name === 'NotAllowedError') setError('Passkey request canceled or timed out. Please try again.');
      else if (e instanceof Error && e.message === '429') setError('Too many attempts. Wait a moment before trying again.');
      else if (e instanceof Error && /^(400|422)$/.test(e.message) && (profile || editing !== null)) {
        errors.fail(fieldProblem('name', 'Use a name of up to 64 characters, on one line.'));
      } else if (e instanceof Error && e.message === '401') {
        errors.fail(editing === '' && !user.keys.length ? fieldProblem('current', 'That password is not correct.')
          : Error(view === 'keys' ? 'That passkey could not confirm the change. Try again, or sign in again first.' : 'Sign in again to continue.'));
      } else setError('Couldn’t save the change. Check your connection and try again.');
    } finally {
      setBusy(false);
    }
  };

  const changeKey = async (id: string) => {
    if (!id && user.keys.length === 0) {
      await enrollPasskey(name.trim(), currentPassword);
      return;
    }
    if (id && user.keys.length === 1 && user.passwordEnabled) {
      await removeLastPasskey(id, end);
      return;
    }
    const proof = await assertion('/keys/verify', { id });
    const result = await call('/keys/change', { assertion: proof, id, name: id ? '' : name.trim(), endConnections: !!id && end });
    if (!id) await completeRegistration(result, 'keys');
  };

  const profile = view === 'profile';
  const save = () => {
    if (!name.trim()) return;
    if (profile) void run(() => call('/account', { name: name.trim() }), 'Profile saved.');
    else if (editing) void run(() => call('/keys/rename', { id: editing, name: name.trim() }), 'Passkey renamed.');
    else void run(() => changeKey(''), 'Passkey added.');
  };

  return (
    <section class="access-panel">
      <h3>{{ profile: 'Edit profile', keys: 'Passkeys', devices: 'Devices' }[view]}</h3>
      {profile && <p>You sign in as <strong>{user.email || user.name}</strong>. Your display name can change without affecting sign-in.</p>}
      {view === 'keys' && editing === null && <>
        <p>{user.keys.length === 0
          ? 'Passkeys are optional. Add one to sign in with your fingerprint, face, or device PIN.'
          : 'Keep a second passkey on another device or in a different password manager.'}</p>
        {user.keys.map(k => (
          <div class="access-row" key={k.id}>
            <strong>{k.label}</strong>
            <small>{k.used ? 'Last used ' + date(k.used) : 'Added ' + date(k.created)}</small>
            <div>
              <button disabled={busy} onClick={() => { setName(k.label); setEditing(k.id); setNotice(''); }}>Rename</button>
              {(user.keys.length > 1 || user.passwordEnabled) && <button class="danger" disabled={busy} onClick={() => {
                const last = user.keys.length === 1;
                const msg = last
                  ? 'Remove “' + k.label + '”? You will still sign in with email and password. Other sessions will be signed out.'
                  : 'Remove “' + k.label + '” and sign out other sessions? Confirm with a different passkey.';
                if (confirm(msg + ending.question(user, end))) {
                  void run(() => changeKey(k.id), 'Passkey removed. Other sessions signed out.' + ending.done(user, end));
                }
              }}>Remove</button>}
            </div>
          </div>
        ))}
        {(user.keys.length > 1 || (user.keys.length === 1 && user.passwordEnabled)) && <EndConnections label={ending.withPasskey} has={user} end={end} change={setEnd} disabled={busy} />}
        {user.keys.length < 10 && <button disabled={busy} onClick={() => {
          setName(''); setEditing(''); setNotice(''); setError('');
        }}>Add passkey</button>}
      </>}
      {(profile || editing !== null) && (
        <form onSubmit={e => { e.preventDefault(); save(); }}>
          <label>{profile ? 'Display name' : 'Passkey name'}
            <input required maxLength={64} value={name} disabled={busy} placeholder={profile ? '' : 'e.g. Travel key'}
              onInput={e => { setName(e.currentTarget.value); setNotice(''); errors.clear(); }} {...errors.at('name')} />
          </label>
          {errors.note('name')}
          {editing === '' && user.keys.length === 0 && (
            <>
              <p>Confirm your current password, then save a passkey on this device or in a password manager.</p>
              <label>Current password
                <input type="password" required autoComplete="current-password" value={currentPassword}
                  disabled={busy} onInput={e => { setCurrentPassword(e.currentTarget.value); errors.clear(); }} {...errors.at('current')} />
              </label>
              {errors.note('current')}
            </>
          )}
          {editing === '' && user.keys.length > 0 && <p>First verify with an existing passkey. Then choose where to save the new one.</p>}
          <button disabled={busy || !name.trim() || (editing === '' && user.keys.length === 0 && !currentPassword)}
            type="submit">{busy ? 'Please wait…' : editing === '' ? (user.keys.length === 0 ? 'Add passkey' : 'Verify and add passkey') : 'Save changes'}</button>
        </form>
      )}
      {view === 'devices' && <>
        <p>Each sign-in creates a session. Browser and device names are approximate.</p>
        {user.devices.map(d => (
          <div class="access-row" key={d.id}>
            <strong>{d.label}</strong>
            {d.current && <em>This session</em>}
            <small>Signed in {date(d.created)}<br />Expires {date(d.expires)}</small>
            {!d.current && <div><button class="danger" disabled={busy} onClick={() => {
              if (confirm('Sign out this session on ' + d.label + '?' + ending.question(user, end))) {
                void run(() => call('/devices/revoke', { id: d.id, endConnections: end }), 'Session signed out.' + ending.done(user, end));
              }
            }}>Sign out session</button></div>}
          </div>
        ))}
        <EndConnections label={ending.withSession} has={user} end={end} change={setEnd} disabled={busy} />
        {(user.devices.length > 1 || total(user) > 0) && <button disabled={busy} onClick={() => {
          if (confirm('Sign out every other session for this account?' + ending.question(user, end))) {
            void run(() => logoutOthers(end), 'Other sessions signed out.' + ending.done(user, end));
          }
        }}>Sign out other sessions</button>}
      </>}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
      {errors.rest()}
      <button class="secondary" disabled={busy} onClick={() => {
        if (!mayClose()) return;
        if (editing === null) back();
        else { setEditing(null); setCurrentPassword(''); setError(''); errors.clear(); }
      }}>{editing === null ? 'Back to account' : 'Cancel'}</button>
    </section>
  );
}
