import { useEffect, useState } from 'preact/hooks';
import { createPasswordAccount, disablePassword, passwordEnabled, passwordLogin, setPassword } from './api';
import type { AccessProps } from './PasswordAccess';

export function Password(props: AccessProps) {
  const settings = props.mode === 'settings';
  const setup = props.mode === 'setup';
  const [enabled, setEnabled] = useState<boolean>();
  const [recover, setRecover] = useState(false);
  const [key, setKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [disabled, setDisabled] = useState(false);
  const [copied, setCopied] = useState(false);
  const creating = settings || recover || setup;
  useEffect(() => {
    if (settings) void passwordEnabled().then(setEnabled, () => setError('Couldn’t check your password settings.'));
  }, [settings]);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (e) {
      if (e instanceof Error && e.message === '429') setError('Too many attempts. Wait a moment and try again.');
      else if (settings) setError('Couldn’t update access. Confirm with this account’s passkey and try again.');
      else if (recover) setError('Couldn’t reset your password. Check your recovery key and try again.');
      else if (setup) setError('Couldn’t create your account. Check the details and try again.');
      else setError('Couldn’t sign in. Check your account name and password.');
    } finally {
      setBusy(false);
    }
  };

  const submit = (form: HTMLFormElement) => {
    if (busy) return;
    const data = new FormData(form);
    const password = String(data.get('password'));
    if (creating) {
      if (!password.trim() || [...password].length < 15 || new TextEncoder().encode(password).length > 512) {
        return setError('Use at least 15 characters and no more than 512 bytes.');
      }
      if (password !== data.get('confirm')) return setError('Passwords do not match.');
    }
    void run(async () => {
      if (props.mode === 'setup') {
        setKey(await createPasswordAccount({
          name: String(data.get('name')).trim(),
          password,
          invite: props.invite,
          setupToken: props.setupTokenRequired ? String(data.get('setupToken')).trim() : undefined,
        }));
      } else if (props.mode === 'login' && !recover) {
        await passwordLogin(String(data.get('name')).trim(), password);
        await props.signedIn();
      } else {
        setKey(await setPassword(password, recover ? String(data.get('key')).trim() : undefined));
      }
    });
  };

  if (key) return (
    <div class="credentials">
      <h2>Save your recovery key</h2>
      <p>Your password is set. Store this single-use key in a safe place. It replaces any previous key and won’t appear again.</p>
      <input aria-label="New recovery key" value={key} readOnly onFocus={e => e.currentTarget.select()} />
      <button onClick={async () => {
        try {
          await navigator.clipboard.writeText(key);
          setCopied(true);
          setError('');
        } catch { setError('Select and copy the key manually.'); }
      }}>{copied ? 'Copied' : 'Copy recovery key'}</button>
      {error && <p role="alert">{error}</p>}
      <button class="secondary" onClick={() => {
        if (settings) props.back();
        else if (setup && props.mode === 'setup') void props.signedIn();
        else { setKey(''); setRecover(false); setError(''); setCopied(false); }
      }}>{settings || setup ? 'I’ve saved my key' : 'Continue to sign in'}</button>
    </div>
  );

  const title = settings ? 'Password and recovery'
    : recover ? 'Reset your password'
    : setup ? (props.invite ? 'Join this site' : 'Create the owner account')
    : 'Sign in with a password';

  return (
    <form key={String(recover)} class="credentials" onSubmit={e => { e.preventDefault(); submit(e.currentTarget); }}>
      <h2>{title}</h2>
      {setup && <p>{props.invite
        ? 'Choose a unique account name and a password of at least 15 characters.'
        : 'You’ll manage this site and invite your team. Your name also serves as your account name.'}</p>}
      {settings && <p>{disabled ? 'Password access is off. Your former recovery key no longer works.'
        : enabled ? 'Password access is on. Changing your password replaces your recovery key.'
        : 'Add a password and get a single-use recovery key. Your account name is shown above.'}</p>}
      {settings && <p>Changes require your passkey and sign out other sessions.</p>}
      {recover && <p>Use your saved key to reset your password and sign out all sessions. Your passkey will still work.</p>}
      {(!settings || enabled !== undefined) && <>
        {recover && <label>Recovery key<input name="key" required type="password" autoComplete="off" /></label>}
        {(setup || (!creating && props.mode === 'login')) && (
          <label>Your name<input name="name" required autoComplete={setup ? 'name' : 'username'} maxLength={64} /></label>
        )}
        {setup && props.setupTokenRequired && (
          <label>Setup token<input name="setupToken" required autoComplete="off" maxLength={256} /></label>
        )}
        <label>{creating ? 'New password' : 'Password'}
          <input name="password" required type="password" autoComplete={creating ? 'new-password' : 'current-password'} />
        </label>
        {creating && <>
          <small>Use at least 15 characters.</small>
          <label>Confirm password<input name="confirm" required type="password" autoComplete="new-password" /></label>
        </>}
        {error && <p role="alert">{error}</p>}
        <button type="submit" disabled={busy}>{busy ? 'Please wait…' : settings ? 'Verify with passkey and save' : recover ? 'Reset password' : setup ? 'Create account' : 'Sign in'}</button>
        {settings && enabled && <button type="button" disabled={busy} class="secondary" onClick={() => {
          if (confirm('Disable password sign-in and invalidate the recovery key?')) void run(async () => {
            await disablePassword();
            setEnabled(false);
            setDisabled(true);
          });
        }}>Disable password sign-in</button>}
      </>}
      {settings && enabled === undefined && error && <p role="alert">{error}</p>}
      {props.mode === 'login' && <button type="button" disabled={busy} class="secondary"
        onClick={() => { setError(''); setRecover(!recover); }}>{recover ? 'Back to password sign-in' : 'Use a recovery key'}</button>}
      <button type="button" disabled={busy} class="secondary" onClick={props.back}>{settings ? 'Back to account' : 'Use a passkey'}</button>
    </form>
  );
}
