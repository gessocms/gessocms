import { useEffect, useState } from 'preact/hooks';
import { askForReset, disablePassword, endSession, Explained, passwordStatus, recoverAccount, setPassword } from './api';
import { EndConnections } from '../connect/EndConnections';
import { ending, type Has } from '../connect/ending';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { LEAVE, SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import type { AccessProps } from './PasswordAccess';
import { RecoveryKey } from './RecoveryKey';
import { PasswordField } from './PasswordField';
import { passwordProblem } from './passwordRule';
import { t } from '../words';

type Recover = Extract<AccessProps, { mode: 'recover' }>;

/** A link by mail first, where the server can send one. A recovery key is the other way. */
export function Password(props: AccessProps) {
  const [byKey, useKey] = useState(false);
  if (props.mode === 'recover' && !props.resetKey && props.byMail !== undefined && !byKey) return <ByMail {...props} other={() => useKey(true)} />;
  return <NewPassword {...props} />;
}

function ByMail({ byMail, instead, back, other }: Recover & { other: () => void }) {
  const [email, setEmail] = useState(byMail ?? '');
  const [sent, setSent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  return <form class="credentials" onSubmit={(e) => {
    e.preventDefault();
    setBusy(true);
    setError('');
    askForReset(email.trim()).then(() => setSent(true), (cause) => setError(cause instanceof Explained ? cause.message : t('auth.Password.the_mail_could_not_be')))
      .finally(() => setBusy(false));
  }}>
    <h1>{sent ? t('auth.Password.look_into_your_mail') : t('auth.Password.reset_your_password')}</h1>
    {sent ? <p role="status">{t('auth.Password.if_has_an_account_here', { email: email.trim() })}</p> : <>
      <p>{t('auth.Password.we_send_you_a_link')}</p>
      {instead}
      <label>{t('auth.Password.email')}<input type="email" autoComplete="username" required maxLength={254} value={email} disabled={busy} onInput={(e) => setEmail(e.currentTarget.value)} /></label>
      {error && <p role="alert">{error}</p>}
      <button type="submit" disabled={busy || !email.trim()}>{busy ? t('auth.Password.please_wait') : t('auth.Password.send_me_a_link')}</button>
      <button type="button" class="secondary" disabled={busy} onClick={other}>{t('auth.Password.use_a_recovery_key')}</button>
    </>}
    <button type="button" class="secondary" disabled={busy} onClick={() => back()}>{t('auth.Password.back_to_sign_in')}</button>
  </form>;
}

/** Password settings, or a new password for someone who cannot sign in. */
function NewPassword(props: AccessProps) {
  const settings = props.mode === 'settings';
  const resetKey = props.mode === 'recover' ? props.resetKey : '';
  const [enabled, setEnabled] = useState<boolean>();
  const [passkeys, setPasskeys] = useState(0);
  const [has, setHas] = useState<Has>({});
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
        setHas(s.has);
      }, () => setError(t('auth.Password.couldnt_check_your_password_settings')));
    }
  }, [settings]);

  const [shown, show] = useState(false);
  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError('');
    errors.clear();
    try {
      await action();
    } catch (e) {
      if (!settings) props.refused();
      if (e instanceof Explained) errors.fail(e);
      else if (resetKey) errors.fail(Error(t('auth.Password.this_link_no_longer_works')));
      else if (!settings) errors.fail(fieldProblem('key', t('auth.Password.couldnt_reset_your_password_check')));
      else if (useCurrent) errors.fail(fieldProblem('current', t('auth.Password.couldnt_update_access_check_your')));
      else errors.fail(Error(t('auth.Password.couldnt_update_access_confirm_with')));
    } finally {
      setBusy(false);
    }
  };

  const submit = (form: HTMLFormElement) => {
    if (busy) return;
    const data = new FormData(form);
    const password = String(data.get('password'));
    const problem = passwordProblem(password);
    if (problem) return errors.fail(fieldProblem('password', problem));
    if (!shown && password !== data.get('confirm')) return errors.fail(fieldProblem('confirm', t('auth.Password.passwords_do_not_match')));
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
      setError(t('auth.Password.couldnt_open_the_sign_in'));
      setBusy(false);
    }
  };

  if (key) return (
    <div class="credentials">
      <Title>{t('auth.Password.save_your_recovery_key')}</Title>
      <p>{t('auth.Password.your_password_is_set_store')}</p>
      <RecoveryKey value={key} />
      {signInAs && <p>{t('auth.Password.next_sign_in_as_with', { strong: <strong>{signInAs}</strong> })}</p>}
      {error && <p role="alert">{error}</p>}
      <button class="secondary" disabled={busy} onClick={() => void done()}>{settings ? t('auth.Password.ive_saved_my_key') : t('auth.Password.continue_to_sign_in')}</button>
    </div>
  );

  return (
    <form class="credentials" onInput={() => type(true)} onSubmit={e => { e.preventDefault(); submit(e.currentTarget); }}>
      <Title>{settings ? t('auth.Password.password_and_recovery') : resetKey ? t('auth.Password.choose_a_new_password') : t('auth.Password.reset_your_password')}</Title>
      {settings && <p>{disabled ? t('auth.Password.password_access_is_off_your')
        : enabled ? t('auth.Password.password_access_is_on_changing')
        : t('auth.Password.add_a_password_and_get')}</p>}
      {settings && <p>{useCurrent
        ? t('auth.Password.enter_your_current_password_this')
        : t('auth.Password.changes_require_your_passkey_and')}</p>}
      {!settings && <p>{resetKey ? t('auth.Password.this_link_works_once_it')
        : t('auth.Password.use_your_saved_key_to')}</p>}
      {!settings && props.instead}
      {(!settings || enabled !== undefined) && <>
        {!settings && !resetKey && <label>{t('auth.Password.recovery_key')}<input name="key" required type="password" autoComplete="off" {...errors.at('key')} /></label>}
        {errors.note('key')}
        {useCurrent && enabled && <label>{t('auth.Password.current_password')}<input name="current" required type="password" autoComplete="current-password" {...errors.at('current')} /></label>}
        {errors.note('current')}
        <PasswordField label={t('auth.Password.new_password')} shown={shown} show={show} name="password" autoComplete="new-password" {...errors.at('password', 'password-hint')} />
        {errors.note('password') ?? <small id="password-hint">{t('auth.passwordRule.short')}</small>}
        {!shown && <label>{t('auth.Password.confirm_password')}<input name="confirm" required type="password" autoComplete="new-password" {...errors.at('confirm')} /></label>}
        {errors.note('confirm')}
        <EndConnections has={has} end={end} change={setEnd} disabled={busy} />
        {errors.rest()}
        <button type="submit" disabled={busy}>{busy ? t('auth.Password.please_wait') : !settings ? t('auth.Password.reset_password') : useCurrent ? t('auth.Password.save_password') : t('auth.Password.verify_with_passkey_and_save')}</button>
        {settings && enabled && passkeys > 0 && <button type="button" disabled={busy} class="secondary" onClick={() => {
          if (confirm(t('auth.Password.disable_password_sign_in_and') + ending.question(has, end))) void run(async () => {
            await disablePassword(end);
            if (end) setHas({});
            setEnabled(false);
            setDisabled(true);
          });
        }}>{t('auth.Password.disable_password_sign_in')}</button>}
      </>}
      {error && <p role="alert">{error}</p>}
      {!settings && !resetKey && <p>{t('auth.Password.lost_the_key_too_ask', { code: <code>{t('auth.Password.gesso_reset_owner')}</code> })}</p>}
      <button type="button" disabled={busy} class="secondary" onClick={() => { if (mayClose()) props.back(); }}>{settings ? t('auth.Password.back_to_account') : t('auth.Password.back_to_sign_in')}</button>
    </form>
  );
}
