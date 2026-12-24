import type { ComponentChildren } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { RecoveryKey } from './RecoveryKey';
import type { Live } from './brush';
import { isSecret, overhear } from './brushEvents';
import { BrushPanel } from './BrushPanel';
import { acceptInvite, call, createOwner, Explained, fetchStatus, login, passwordLogin, type Status } from './api';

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

/** Reset links carry their key after `#`, which never reaches a server log. */
function takeReset(): string {
  if (!location.search.startsWith('?reset')) return '';
  const key = location.hash.slice(1);
  history.replaceState(null, '', location.pathname);
  return key;
}

const MIN_PASSWORD = 15;

/** Whether the workspace has something to show. */
const workspaceOpen = () => !!document.querySelector('.dashboard h1, .shell iframe');

/** Renders `children` only for a signed-in user; otherwise the sign-in page. */
export function AuthGate({ children }: { children: ComponentChildren }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [passkey, setPasskey] = useState(false);
  const [resetKey, setResetKey] = useState(takeReset);
  const [recover, setRecover] = useState(!!resetKey);
  const [code, setCode] = useState<string>();
  const [invite] = useState(takeInvite);
  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [setupToken, setSetupToken] = useState('');
  const [recoveryKey, setRecoveryKey] = useState('');
  useUnsaved(!!recoveryKey, SHOWN_ONCE);
  const [error, setError] = useState('');
  const errors = useFieldErrors();
  const [busy, setBusy] = useState(false);
  const [RecoverForm, setRecoverForm] = useState<typeof import('./Password').Password | null>(null);
  const [TwoStep, setTwoStep] = useState<typeof import('./TwoFactor').TwoFactor | null>(null);

  const [Sso, setSso] = useState<typeof import('./Sso').SsoPanel | null>(null);
  // With a required provider the other ways in are behind a button.
  const [other, setOther] = useState(false);
  const offer = status && !status.setupRequired ? status.sso : undefined;
  useEffect(() => {
    if (!offer) return;
    const url = './sso.js';
    void (import.meta.env.DEV ? import('./Sso') : import(/* @vite-ignore */ url)).then(
      (m) => setSso(() => m.SsoPanel),
      () => { setOther(true); setError('Couldn’t load every way to sign in. Reload and try again.'); },
    );
  }, [!!offer]);

  const brush = useRef<Live | null>(null);
  const [secret, hide] = useState(false);
  // The page as it was when the sign-in succeeded: it stays for the last
  // animation, on top of the workspace, which is loading already.
  const page = useRef<ComponentChildren>(null);
  const [leaving, setLeaving] = useState<'' | 'fading' | 'gone'>('');
  const entered = !!status?.user && !recoveryKey && !resetKey;
  const top = useRef<number | null>(null);
  if (entered) top.current ??= -scrollY;
  useLayoutEffect(() => {
    if (!entered) return;
    scrollTo(0, 0);
    if (!brush.current) return setLeaving('gone');
    let timer = 0;
    const gone = () => setLeaving('gone');
    const fade = () => {
      clearTimeout(timer);
      setLeaving('fading');
      timer = window.setTimeout(gone, 120);
    };
    // Frames can be late or stop. Nobody waits longer than this.
    timer = window.setTimeout(gone, 600);
    brush.current.done(workspaceOpen, fade);
    return () => clearTimeout(timer);
  }, [entered]);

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
  useEffect(() => {
    if (!recover) return;
    const url = './password.js?v=2';
    void (import.meta.env.DEV ? import('./Password') : import(/* @vite-ignore */ url)).then(
      (m) => setRecoverForm(() => m.Password),
      () => setError("Couldn’t load recovery. Reload and try again."),
    );
  }, [recover]);
  const mustEnrol = !!status?.twoFactorSetup && !recoveryKey && !recover;
  // A field that goes away with its screen does not say so.
  useEffect(() => hide(isSecret(document.activeElement)), [code === undefined, passkey, recover, !!recoveryKey, mustEnrol, entered]);
  useEffect(() => {
    if (!mustEnrol) return;
    const url = './twofactor.js?v=2';
    void (import.meta.env.DEV ? import('./TwoFactor') : import(/* @vite-ignore */ url)).then(
      (m) => setTwoStep(() => m.TwoFactor),
      () => setError('Couldn’t load two-step sign-in. Reload and try again.'),
    );
  }, [mustEnrol]);

  const refused = () => brush.current?.refused();
  const feel = (e: Event) => overhear(e, brush.current, hide, busy);
  const signin = () => (
    <main class={`signin ${entered ? 'leaving ' + leaving : ''}`} inert={entered}
      style={entered ? { top: `${top.current}px` } : undefined} onFocusIn={feel} onFocusOut={feel} onInput={feel}>
      <BrushPanel live={brush} code={status?.brush} secret={secret} wait={!status && !error} />
      {page.current}
    </main>
  );
  const show = (content: ComponentChildren) => {
    page.current = content;
    return <>{null}{signin()}</>;
  };

  if (entered) return <>{children}{page.current && leaving !== 'gone' ? signin() : null}</>;
  if (!status) return show(error
    ? <section><p role="alert">{error}</p><button onClick={refresh}>Try again</button></section>
    : <p role="status">Opening Gesso…</p>);

  const setup = status.setupRequired;
  const needsSetupToken = setup && !!status.setupTokenRequired;
  const create = setup || !!invite;
  const passkeyOk = window.isSecureContext && !!window.PublicKeyCredential;

  if (recoveryKey) return show(
    <>
      <section>
        <span class="wordmark" aria-label="Gesso">gesso<i /></span>
        <h1>Save your recovery key</h1>
        <p>Store this single-use key in a safe place. It replaces any previous key and won’t appear again.</p>
        <RecoveryKey value={recoveryKey} />
        <button class="secondary" onClick={() => { setRecoveryKey(''); void refresh(); }}>I’ve saved my key</button>
      </section>
    </>
  );

  if (mustEnrol) return show(
    <>
      <section>
        <span class="wordmark" aria-label="Gesso">gesso<i /></span>
        {TwoStep ? <TwoStep done={refresh} refused={refused} ways={status.twoFactorSetup} /> : <p role="status">Loading…</p>}
        {offer && Sso && status.twoFactorSetup?.provider && <Sso again offer={{ ...offer, required: true }} invite={null} resetKey="" refused={refused} />}
        {error && <p role="alert">{error}</p>}
        <button class="secondary" onClick={() => void call('/logout', {}).then(refresh, () => setError('Couldn’t sign out. Try again.'))}>Sign out</button>
      </section>
    </>
  );

  // A key typed by hand is for a new password.
  const sso = offer && Sso && (create || !recover || resetKey) && (
    <Sso key={String(other)} offer={{ ...offer, required: offer.required && !other }} invite={invite} resetKey={resetKey} refused={refused}
      other={offer.required && !invite && !other ? () => setOther(true) : undefined} />
  );
  if (offer?.required && (invite || !other)) return show(
    <>
      <section>
        <span class="wordmark" aria-label="Gesso">gesso<i /></span>
        <h1>{invite ? 'Join this site' : 'Welcome back'}</h1>
        {sso || <p role="status">Loading…</p>}
        {error && <p role="alert">{error}</p>}
      </section>
    </>
  );

  if ((passkey || recover) && !create) return show(
    <>
      <section>
        <span class="wordmark" aria-label="Gesso">gesso<i /></span>
        {passkey ? (
          <>
            <h1>Welcome back</h1>
            <p>Sign in with the passkey you saved for this site.</p>
            <button disabled={busy || !passkeyOk} onClick={async () => {
              setBusy(true);
              setError('');
              try {
                await login();
                await refresh();
              } catch (err) {
                if (err instanceof DOMException && err.name === 'NotAllowedError') {
                  setError('Passkey request canceled or timed out. Try again when you’re ready.');
                } else {
                  refused();
                  setError(err instanceof Explained ? err.message : 'Couldn’t sign in. Try the device or password manager where you saved your passkey.');
                }
              } finally {
                setBusy(false);
              }
            }}>{busy ? 'Waiting for your passkey…' : 'Sign in with passkey'}</button>
            {!passkeyOk && <p role="alert">Open Gesso in a passkey-compatible browser over HTTPS or on localhost.</p>}
            {error && <p role="alert">{error}</p>}
            <button type="button" class="secondary" disabled={busy} onClick={() => { setPasskey(false); setError(''); }}>Use email and password</button>
          </>
        ) : RecoverForm ? (
          <RecoverForm mode="recover" resetKey={resetKey} instead={sso} refused={refused} back={(as) => {
            setRecover(false);
            setResetKey('');
            setError('');
            setPassword('');
            if (as) setEmail(as);
            // The session that was here has ended. Its workspace may not open for a moment.
            if (as !== undefined) setStatus((now) => now && { ...now, user: null });
            void refresh();
          }} />
        ) : (
          <p role="status">Loading…</p>
        )}
      </section>
    </>
  );

  const run = async (e: Event) => {
    e.preventDefault();
    if (busy) return;
    setError('');
    errors.clear();
    if (create) {
      if ([...password].length < MIN_PASSWORD || new TextEncoder().encode(password).length > 512) {
        return errors.fail(fieldProblem('password', 'Use at least 15 characters and no more than 512 bytes.'));
      }
      if (password !== confirm) return errors.fail(fieldProblem('confirm', 'Passwords do not match.'));
    }
    setBusy(true);
    try {
      if (setup) {
        const data = await createOwner({
          name: name.trim(),
          email: email.trim(),
          password,
          setupToken: needsSetupToken ? setupToken.trim() : undefined,
        });
        setRecoveryKey(data.recoveryKey);
      } else if (invite) {
        const data = await acceptInvite({
          token: invite,
          name: name.trim(),
          email: email.trim(),
          password,
        });
        setRecoveryKey(data.recoveryKey);
      } else {
        if (await passwordLogin(email.trim(), password, code)) await refresh();
        else setCode('');
      }
    } catch (err) {
      refused();
      if (err instanceof Explained) {
        errors.fail(err);
      } else if (invite) {
        errors.fail(Error('Couldn’t join. Try again or ask the owner for a new invitation.'));
      } else if (setup) {
        errors.fail(Error('Couldn’t create your account. Check the site address and try again.'));
      } else if (code) {
        setCode('');
        errors.fail(fieldProblem('code', 'That code didn’t work. Wait for the next one, or use a recovery code.'));
      } else {
        errors.fail(fieldProblem('password', 'Couldn’t sign in. Check your email and password.'));
      }
    } finally {
      setBusy(false);
    }
  };

  return show(
    <>
      {/* Accounts made before emails were asked for sign in with their name. */}
      <form onSubmit={run} noValidate={!create}>
        <span class="wordmark" aria-label="Gesso">gesso<i /></span>
        <h1>{setup ? 'Create the owner account' : invite ? 'Join this site' : 'Welcome back'}</h1>
        <p>{setup ? 'You’ll manage this site and invite your team. Sign in later with this email and password.'
          : invite ? 'Choose a name, email, and password to accept your invitation.'
          : code !== undefined ? 'Enter the six digits your authenticator app shows for this site. A recovery code works too.'
          : 'Sign in with the email and password for this site.'}</p>
        {code === undefined && sso}
        {code !== undefined ? <label>
          Code
          <input key="code" autoComplete="one-time-code" autoCapitalize="none" spellcheck={false} value={code} maxLength={64} required autoFocus
            disabled={busy} onInput={(e) => setCode(e.currentTarget.value)} {...errors.at('code')} />
          {errors.note('code')}
        </label> : <>
        {create && (
          <label>
            Your name
            <input autoComplete="name" value={name} maxLength={64} required
              disabled={busy} onInput={(e) => setName(e.currentTarget.value)} />
          </label>
        )}
        <label>
          Email
          <input type="email" autoComplete="username" value={email} maxLength={254} required
            disabled={busy} onInput={(e) => setEmail(e.currentTarget.value)} />
        </label>
        <label>
          {create ? 'New password' : 'Password'}
          <input type="password" autoComplete={create ? 'new-password' : 'current-password'}
            value={password} required disabled={busy}
            onInput={(e) => setPassword(e.currentTarget.value)}
            {...errors.at('password', create ? 'password-hint' : undefined)} />
          {!create && errors.note('password')}
        </label>
        </>}
        {create && (
          <>
            <small id="password-hint">Use at least 15 characters.</small>
            {errors.note('password')}
            <label>
              Confirm password
              <input type="password" autoComplete="new-password" value={confirm} required
                disabled={busy} onInput={(e) => setConfirm(e.currentTarget.value)} {...errors.at('confirm')} />
            </label>
            {errors.note('confirm')}
          </>
        )}
        {needsSetupToken && (
          <label>
            Setup token
            <input autoComplete="off" value={setupToken} maxLength={256} required
              disabled={busy} onInput={(e) => setSetupToken(e.currentTarget.value)} />
          </label>
        )}
        <button type="submit" disabled={busy || (create && !name.trim()) || !email.trim() || !password
          || (needsSetupToken && !setupToken.trim()) || code?.trim() === ''}>
          {busy ? 'Please wait…' : create ? 'Create account' : 'Sign in'}
        </button>
        {code !== undefined ? (
          <button type="button" class="secondary" disabled={busy}
            onClick={() => { errors.clear(); setCode(undefined); }}>Back</button>
        ) : !create && (
          <>
            <button type="button" class="secondary" disabled={busy}
              onClick={() => { errors.clear(); setPasskey(true); }}>Sign in with a passkey</button>
            <button type="button" class="secondary" disabled={busy}
              onClick={() => { errors.clear(); setRecover(true); }}>Use a recovery key</button>
          </>
        )}
        {error && <p role="alert">{error}</p>}
        {errors.rest()}
        <p class="auth-note">{create
          ? 'You can add a passkey later from Account settings. You’ll get a single-use recovery key after this step.'
          : code !== undefined ? 'Lost your phone and your recovery codes? Ask an owner of this site for a reset link.'
          : 'New here? Ask the site owner for an invitation link.'}</p>
      </form>
    </>
  );
}
