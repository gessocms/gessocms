import { useEffect, useState } from 'preact/hooks';
import { disablePassword, endSession, Explained, passwordStatus, recoverAccount, setPassword } from './api';
import { EndConnections } from '../connect/EndConnections';
import { ending } from '../connect/notice';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { LEAVE, SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import type { AccessProps } from './PasswordAccess';
import { RecoveryKey } from './RecoveryKey';

/** Password settings, or a new password for someone who cannot sign in. */
export function Password(props: AccessProps) {
  const settings = props.mode === 'settings';
  const resetKey = props.mode === 'recover' ? props.resetKey : '';
  const [enabled, setEnabled] = useState<boolean>();
  const [passkeys, setPasskeys] = useState(0);
  const [connections, setConnections] = useState(0);
  const [end, setEnd] = useState(true);
  const [key, setKey] = useState('');
  const [signInAs, setSignInAs] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [disabled, setDisabled] = useState(false);
  const [typed, type] = useState(false);
  const errors = useFieldErrors();
  const { mayClose } = useUnsaved(!!key || typed, key ? SHOWN_ONCE : LEAVE);
  const Title = settings ? 'h2' : 'h1';
  const useCurrent = settings && passkeys === 0;
  useEffect(() => {
    if (settings) {
      void passwordStatus().then((s) => {
        setEnabled(s.enabled);
        setPasskeys(s.passkeys);
        setConnections(s.connections);
      }, () => setError('Couldn’t check your password settings.'));
    }
  }, [settings]);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError('');
    errors.clear();
    try {
      await action();
    } catch (e) {
      if (!settings) props.refused();
      if (e instanceof Explained) errors.fail(e);
      else if (e instanceof Error && e.message === '429') errors.fail(Error('Too many attempts. Wait a moment and try again.'));
      else if (resetKey) errors.fail(Error('This link no longer works. It may be used or expired. Ask for a new one.'));
      else if (!settings) errors.fail(fieldProblem('key', 'Couldn’t reset your password. Check your recovery key and try again.'));
      else if (useCurrent) errors.fail(fieldProblem('current', 'Couldn’t update access. Check your current password and try again.'));
      else errors.fail(Error('Couldn’t update access. Confirm with this account’s passkey and try again.'));
    } finally {
      setBusy(false);
    }
  };

  const submit = (form: HTMLFormElement) => {
    if (busy) return;
    const data = new FormData(form);
    const password = String(data.get('password'));
    if (!password.trim() || [...password].length < 15 || new TextEncoder().encode(password).length > 512) {
      return errors.fail(fieldProblem('password', 'Use at least 15 characters and no more than 512 bytes.'));
    }
    if (password !== data.get('confirm')) return errors.fail(fieldProblem('confirm', 'Passwords do not match.'));
    void run(async () => {
      if (settings) return setKey(await setPassword(password, useCurrent ? String(data.get('current') ?? '') : undefined, end));
      const account = await recoverAccount(resetKey || String(data.get('key')).trim(), password);
      setSignInAs(account.signInAs);
      setKey(account.recoveryKey);
    });
  };

  // Somebody else can be signed in on this browser: the link belongs to another account.
  const done = async () => {
    if (settings) return props.back();
    setBusy(true);
    setError('');
    try {
      await endSession();
      props.back(signInAs);
    } catch {
      setError('Couldn’t open the sign-in page. Check your connection and try again.');
      setBusy(false);
    }
  };

  if (key) return (
    <div class="credentials">
      <Title>Save your recovery key</Title>
      <p>Your password is set. Store this single-use key in a safe place. It replaces any previous key and won’t appear again.</p>
      <RecoveryKey value={key} />
      {signInAs && <p>Next, sign in as <strong>{signInAs}</strong> with your new password.</p>}
      {error && <p role="alert">{error}</p>}
      <button class="secondary" disabled={busy} onClick={() => void done()}>{settings ? 'I’ve saved my key' : 'Continue to sign in'}</button>
    </div>
  );

  return (
    <form class="credentials" onInput={() => type(true)} onSubmit={e => { e.preventDefault(); submit(e.currentTarget); }}>
      <Title>{settings ? 'Password and recovery' : resetKey ? 'Choose a new password' : 'Reset your password'}</Title>
      {settings && <p>{disabled ? 'Password access is off. Your former recovery key no longer works.'
        : enabled ? 'Password access is on. Changing your password replaces your recovery key.'
        : 'Add a password and get a single-use recovery key. Your account name is shown above.'}</p>}
      {settings && <p>{useCurrent
        ? 'Enter your current password. This signs out other sessions.'
        : 'Changes require your passkey and sign out other sessions.'}</p>}
      {!settings && <p>{resetKey ? 'This link works once. It signs out every device that uses this account.'
        : 'Use your saved key to reset your password and sign out all sessions. Your passkey will still work.'}</p>}
      {(!settings || enabled !== undefined) && <>
        {!settings && !resetKey && <label>Recovery key<input name="key" required type="password" autoComplete="off" {...errors.at('key')} /></label>}
        {errors.note('key')}
        {useCurrent && enabled && <label>Current password<input name="current" required type="password" autoComplete="current-password" {...errors.at('current')} /></label>}
        {errors.note('current')}
        <label>New password<input name="password" required type="password" autoComplete="new-password" {...errors.at('password', 'password-hint')} /></label>
        <small id="password-hint">Use at least 15 characters.</small>
        {errors.note('password')}
        <label>Confirm password<input name="confirm" required type="password" autoComplete="new-password" {...errors.at('confirm')} /></label>
        {errors.note('confirm')}
        <EndConnections count={connections} end={end} change={setEnd} disabled={busy} />
        {errors.rest()}
        <button type="submit" disabled={busy}>{busy ? 'Please wait…' : !settings ? 'Reset password' : useCurrent ? 'Save password' : 'Verify with passkey and save'}</button>
        {settings && enabled && passkeys > 0 && <button type="button" disabled={busy} class="secondary" onClick={() => {
          if (confirm('Disable password sign-in and invalidate the recovery key?' + ending.question(connections, end))) void run(async () => {
            await disablePassword(end);
            if (end) setConnections(0);
            setEnabled(false);
            setDisabled(true);
          });
        }}>Disable password sign-in</button>}
      </>}
      {error && <p role="alert">{error}</p>}
      {!settings && !resetKey && <p>Lost the key too? Ask an owner of this site for a reset link. Owners can run <code>gesso reset-owner</code> on the server.</p>}
      <button type="button" disabled={busy} class="secondary" onClick={() => { if (mayClose()) props.back(); }}>{settings ? 'Back to account' : 'Back to sign in'}</button>
    </form>
  );
}
