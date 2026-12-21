import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { PasswordAccess } from './PasswordAccess';
import { fetchStatus, login, register, type Status } from './api';

/** Invite tokens arrive as `?invite=...`; drop them from the URL once read. */
function takeInvite(): string | null {
  const url = new URL(location.href);
  const token = url.searchParams.get('invite');
  if (token) {
    url.searchParams.delete('invite');
    history.replaceState(null, '', url.pathname + url.search + url.hash);
  }
  return token;
}

/** Renders `children` only for a signed-in user; otherwise the sign-in page. */
export function AuthGate({ children }: { children: ComponentChildren }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [passkey, setPasskey] = useState(false);
  const [invite] = useState(takeInvite);
  const [name, setName] = useState('');
  const [setupToken, setSetupToken] = useState('');
  const [error, setError] = useState('');

  const [busy, setBusy] = useState(false);
  const refresh = async () => {
    setError('');
    try {
      setStatus(await fetchStatus());
    } catch {
      setStatus(null);
      setError("Couldn’t reach Gesso. Check your connection and try again.");
    }
  };
  useEffect(() => void refresh(), []);

  if (status?.user) return <>{children}</>;
  if (!status) return (
    <main class="signin">
      {error ? <section><p role="alert">{error}</p><button onClick={refresh}>Try again</button></section>
        : <p role="status">Opening Gesso…</p>}
    </main>
  );

  const setup = status.setupRequired;
  const needsSetupToken = setup && !!status.setupTokenRequired;
  const create = setup || !!invite;
  if (!passkey) return (
    <main class="signin">
      <section>
        <span class="wordmark" aria-label="Gesso">gesso<i /></span>
        {create ? (
          <PasswordAccess
            mode="setup"
            invite={invite}
            setupTokenRequired={needsSetupToken}
            back={() => { setError(''); setPasskey(true); }}
            signedIn={refresh}
          />
        ) : (
          <PasswordAccess
            mode="login"
            back={() => { setError(''); setPasskey(true); }}
            signedIn={refresh}
          />
        )}
      </section>
    </main>
  );
  const unsupported = !window.isSecureContext || !window.PublicKeyCredential;
  const run = async (e: Event) => {
    e.preventDefault();
    if (busy || unsupported) return;
    setError('');
    setBusy(true);
    try {
      if (setup) await register('setup', needsSetupToken
        ? { name: name.trim(), setupToken: setupToken.trim() }
        : { name: name.trim() });
      else if (invite) await register('invite', { token: invite, name: name.trim() });
      else await login();
      await refresh();
    } catch (err) {
      if (err instanceof DOMException && err.name === 'NotAllowedError') {
        setError('Passkey request canceled or timed out. Try again when you’re ready.');
      } else if (invite) {
        setError('Couldn’t join. Try again or ask the owner for a new invitation.');
      } else {
        setError(setup ? 'Couldn’t create your account. Check the site address and try again.'
          : 'Couldn’t sign in. Try the device or password manager where you saved your passkey.');
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <main class="signin">
      <form onSubmit={run}>
        <span class="wordmark" aria-label="Gesso">gesso<i /></span>
        <h1>{setup ? 'Create the owner account' : invite ? 'Join this site' : 'Welcome back'}</h1>
        <p>{setup ? 'You’ll manage this site and invite your team. Your name also serves as your account name.'
          : invite ? 'Choose a unique account name and create a passkey to accept your invitation.'
          : 'Sign in with the passkey you saved for this site.'}</p>
        {create && (
          <label>
            Your name
            <input autoComplete="name" value={name} maxLength={64} required
              disabled={busy} onInput={(e) => setName(e.currentTarget.value)} />
          </label>
        )}
        {needsSetupToken && (
          <label>
            Setup token
            <input autoComplete="off" value={setupToken} maxLength={256} required
              disabled={busy} onInput={(e) => setSetupToken(e.currentTarget.value)} />
          </label>
        )}
        {unsupported ? <p role="alert">Open Gesso in a passkey-compatible browser over HTTPS or on localhost.</p> : (
          <button type="submit" disabled={busy || (create && !name.trim()) || (needsSetupToken && !setupToken.trim())}>
            {busy ? 'Waiting for your passkey…' : create ? 'Create passkey' : 'Sign in with passkey'}
          </button>
        )}
        <button type="button" class="secondary" disabled={busy}
          onClick={() => { setError(''); setPasskey(false); }}>Use a password</button>
        {error && <p role="alert">{error}</p>}
        <p class="auth-note">{create
          ? 'A passkey is optional. You can create one later from Account settings.'
          : 'New here? Ask the site owner for an invitation link.'}</p>
      </form>
    </main>
  );
}
