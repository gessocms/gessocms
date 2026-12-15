import { useEffect, useRef, useState } from 'preact/hooks';
import { PasswordAccess } from './PasswordAccess';
import { createInvite, fetchStatus, logoutOthers, type Status } from './api';

export function Account({ close }: { close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [revoked, setRevoked] = useState(false);
  const [settings, setSettings] = useState(false);
  const [user, setUser] = useState<Status['user']>(null);
  const [role, setRole] = useState<'viewer' | 'editor'>('viewer');
  const [link, setLink] = useState('');
  const [copied, setCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    dialog.current?.showModal();
    void fetchStatus().then(({ user }) => {
      if (user) setUser(user);
      else setError('Your session expired. Reload to sign in again.');
    }, () => setError('Couldn’t load your account. Close and try again.'));
  }, []);

  async function run(action: () => Promise<void>, message: string) {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch {
      setError(message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog class="account" ref={dialog} aria-labelledby="account-title" onClose={close}>
      <header>
        <h2 id="account-title">Account settings</h2>
        <button aria-label="Close account" onClick={close}>×</button>
      </header>
      {user ? <>
        <div class="identity">
          <span aria-hidden="true">{Array.from(user.name)[0]}</span>
          <p><strong>{user.name}</strong><small>{user.role}</small></p>
        </div>
        {settings ? <PasswordAccess mode="settings" back={() => setSettings(false)} /> :
          <button class="security-link" onClick={() => setSettings(true)}>Password and recovery →</button>}
        {!settings && <button class="security-link" disabled={busy} onClick={() => {
          if (confirm('Sign out every other session for this account?')) void run(async () => {
            await logoutOthers();
            setRevoked(true);
          }, 'Couldn’t sign out other sessions. Try again.');
        }}>Sign out other sessions</button>}
        {!settings && revoked && <p role="status">Other sessions signed out.</p>}
        {!settings && user.role === 'owner' && <section>
          <h3>Invite a teammate</h3>
          {link ? <>
            <p>Share this {role} link privately. It works once and expires in 72 hours.</p>
            <input aria-label="Invitation link" readOnly value={link} onFocus={e => e.currentTarget.select()} />
            <button disabled={busy} onClick={() => run(async () => {
              await navigator.clipboard.writeText(link);
              setCopied(true);
            }, 'Select the link above and copy it manually.')}>{copied ? 'Copied' : 'Copy link'}</button>
          </> : <>
            <label>Access
              <select value={role} disabled={busy} onChange={e => setRole(e.currentTarget.value === 'editor' ? 'editor' : 'viewer')}>
                <option value="viewer">Viewer · Read only</option>
                <option value="editor">Editor · Edit and publish</option>
              </select>
            </label>
            <button disabled={busy} onClick={() => run(async () => setLink(await createInvite(role)),
              'Couldn’t create an invitation. Try again.')}>Create invite link</button>
          </>}
          {location.hostname === 'localhost' && <p>Local site · Open the link on this computer in a signed-out browser profile.</p>}
        </section>}
      </> : !error && <p>Loading account…</p>}
      {error && <p role="alert">{error}</p>}
    </dialog>
  );
}
