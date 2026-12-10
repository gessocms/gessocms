import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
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
  const [invite] = useState(takeInvite);
  const [name, setName] = useState('');
  const [error, setError] = useState('');

  const refresh = () => fetchStatus().then(setStatus, () => setError("Couldn't reach the server."));
  useEffect(() => void refresh(), []);

  if (status?.user) return <>{children}</>;
  if (!status) return <p class="load-error">{error || 'Loading…'}</p>;

  const create = status.setupRequired || invite !== null;
  const run = (e: Event) => {
    e.preventDefault();
    setError('');
    (status.setupRequired
      ? register('setup', { name })
      : invite
        ? register('invite', { token: invite, name })
        : login()
    ).then(refresh, () => setError('Sign-in failed.')); // deliberately generic
  };

  return (
    <main class="signin">
      <form onSubmit={run}>
        <h1>{status.setupRequired ? 'Create the owner account' : invite ? 'Accept invite' : 'Sign in'}</h1>
        {create && (
          <label class="field">
            Your name
            <input value={name} maxLength={64} required onInput={(e) => setName(e.currentTarget.value)} />
          </label>
        )}
        <button class="btn-ai" type="submit">
          {create ? 'Create passkey' : 'Sign in with passkey'}
        </button>
        {error && <p role="alert" class="load-error">{error}</p>}
      </form>
    </main>
  );
}
