import type { ComponentChildren } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { fieldProblem, useFieldErrors } from '../ui/fieldErrors';
import { SHOWN_ONCE, useUnsaved } from '../ui/unsaved';
import { PasswordField } from './PasswordField';
import { RecoveryKey } from './RecoveryKey';
import type { Live } from './brush';
import { isSecret, overhear } from './brushEvents';
import { BrushPanel } from './BrushPanel';
import { passwordProblem } from './passwordRule';
import { invitedAs } from './roles';
import { acceptInvite, call, createOwner, Explained, fetchStatus, login, passwordLogin, readInvite, type Invitation, type Status } from './api';
import { t } from '../words';
import { asked, speak } from '../words/speak';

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

/** A link for somebody from support, in the same way. */
function takeSupport(): string {
  if (!location.search.startsWith('?support')) return '';
  const token = location.hash.slice(1);
  history.replaceState(null, '', location.pathname);
  return token;
}

/**
 * The first page asks ahead for what the workspace reads, and with a session that ended the answers are
 * refusals. The browser hands each of them out once, so they are taken here and not after the sign-in.
 */
function dropAnswers() {
  for (const link of document.querySelectorAll<HTMLLinkElement>('link[rel="preload"][as="fetch"]')) {
    if (!link.href.endsWith('/status')) void fetch(link.href).catch(() => {});
    link.remove();
  }
}

/** Whether the workspace has something to show. */
const workspaceOpen = () => !!document.querySelector('.dashboard h1, .shell iframe');

/** Renders `children` only for a signed-in user; otherwise the sign-in page. */
export function AuthGate({ children }: { children: ComponentChildren }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [passkey, setPasskey] = useState(false);
  const [resetKey, setResetKey] = useState(takeReset);
  const [recover, setRecover] = useState(!!resetKey);
  const [support] = useState(takeSupport);
  const [moving, setMoving] = useState<boolean>();
  const [arrive, setArrive] = useState<typeof import('./Arrive')>();
  const [code, setCode] = useState<string>();
  const [invite] = useState(takeInvite);
  /** `undefined` until the server has said who invites. */
  const [invitation, setInvitation] = useState<Invitation | null | undefined>();
  const [unread, setUnread] = useState(false);
  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [shown, showPassword] = useState(false);
  const [setupToken, setSetupToken] = useState('');
  const [recoveryKey, setRecoveryKey] = useState('');
  useUnsaved(!!recoveryKey, SHOWN_ONCE);
  const [error, setError] = useState('');
  const errors = useFieldErrors();
  const [busy, setBusy] = useState(false);
  const [RecoverForm, setRecoverForm] = useState<typeof import('./Password').Password | null>(null);
  const [TwoStep, setTwoStep] = useState<typeof import('./TwoFactor').TwoFactor | null>(null);

  const [Sso, setSso] = useState<typeof import('./SsoPanel').SsoPanel | null>(null);
  // With a required provider the other ways in are behind a button.
  const [other, setOther] = useState(false);
  const offer = status && !status.setupRequired ? status.sso : undefined;
  useEffect(() => {
    if (!offer) return;
    const url = './sso.js';
    void (import.meta.env.DEV ? import('./SsoPanel') : import(/* @vite-ignore */ url)).then(
      (m) => setSso(() => m.SsoPanel),
      () => { setOther(true); setError(t('auth.AuthGate.couldnt_load_every_way_to')); },
    );
  }, [!!offer]);

  const brush = useRef<Live | null>(null);
  const [secret, hide] = useState(false);
  // The page as it was when the sign-in succeeded: it stays for the last
  // animation, on top of the workspace, which is loading already.
  const page = useRef<ComponentChildren>(null);
  const [leaving, setLeaving] = useState<'' | 'fading' | 'gone'>('');
  const entered = !!status?.user && !recoveryKey && !resetKey && !support;
  const outside = !!status && !entered;
  useEffect(() => { if (outside) dropAnswers(); }, [outside]);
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
      setError(t('auth.AuthGate.couldnt_reach_gesso_check_your'));
    }
  };
  useEffect(() => void refresh(), []);
  // Without an answer the form still works, and says less.
  useEffect(() => void (invite && readInvite(invite).then(setInvitation, () => setUnread(true))), []);
  useEffect(() => {
    if (!recover) return;
    const url = './password.js';
    void (import.meta.env.DEV ? import('./Password') : import(/* @vite-ignore */ url)).then(
      (m) => setRecoverForm(() => m.Password),
      () => setError(t('auth.AuthGate.couldnt_load_recovery_reload_and')),
    );
  }, [recover]);
  // Bringing a site from another server, and coming to help: once in the life of a site.
  const move = !!status?.setupRequired && !recoveryKey && (moving ?? !!status.moveProblem);
  useEffect(() => {
    if (!support && !move) return;
    const url = './arrive.js';
    void (import.meta.env.DEV ? import('./Arrive') : import(/* @vite-ignore */ url)).then(
      (m) => setArrive(m),
      () => setError(t('auth.AuthGate.this_part_of_gesso_couldnt')),
    );
  }, [move]);
  const mustEnrol = !!status?.twoFactorSetup && !recoveryKey && !recover;
  // A field that goes away with its screen does not say so.
  useEffect(() => hide(isSecret(document.activeElement)), [code === undefined, passkey, recover, !!recoveryKey, mustEnrol, entered]);
  useEffect(() => {
    if (!mustEnrol) return;
    const url = './twofactor.js';
    void (import.meta.env.DEV ? import('./TwoFactor') : import(/* @vite-ignore */ url)).then(
      (m) => setTwoStep(() => m.TwoFactor),
      () => setError(t('auth.AuthGate.couldnt_load_two_step_sign')),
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
  if (!status || (invite && invitation === undefined && !unread && !error)) return show(error
    ? <section><p role="alert">{error}</p><button onClick={refresh}>{t('auth.AuthGate.try_again')}</button></section>
    : <p role="status">{t('auth.AuthGate.opening_gesso')}</p>);

  if (support || move) return show(!arrive
    ? <section>{error ? <p role="alert">{error}</p> : <p role="status">{t('auth.AuthGate.loading')}</p>}</section>
    : support ? <arrive.Enter token={support} />
    : <arrive.Move needsToken={!!status.setupTokenRequired} problem={status.moveProblem} back={() => { setMoving(false); setError(''); }} />);

  const own = asked();
  const setup = status.setupRequired;
  const needsSetupToken = setup && !!status.setupTokenRequired;
  const create = setup || !!invite;
  const joining = invitation?.site ? t('auth.AuthGate.join_site', { site: invitation.site }) : t('auth.AuthGate.join_this_site');
  const passkeyOk = window.isSecureContext && !!window.PublicKeyCredential;

  if (recoveryKey) return show(
    <>
      <section>
        <span class="wordmark" aria-label={t('auth.AuthGate.gesso')}>{t('auth.AuthGate.gesso_2')}<i /></span>
        <h1>{t('auth.AuthGate.save_your_recovery_key')}</h1>
        <p>{t('auth.AuthGate.store_this_single_use_key')}</p>
        <RecoveryKey value={recoveryKey} />
        <button class="secondary" onClick={() => { setRecoveryKey(''); void refresh(); }}>{t('auth.AuthGate.ive_saved_my_key')}</button>
      </section>
    </>
  );

  if (mustEnrol) return show(
    <>
      <section>
        <span class="wordmark" aria-label={t('auth.AuthGate.gesso')}>{t('auth.AuthGate.gesso_2')}<i /></span>
        {TwoStep ? <TwoStep done={refresh} refused={refused} ways={status.twoFactorSetup} /> : <p role="status">{t('auth.AuthGate.loading')}</p>}
        {offer && Sso && status.twoFactorSetup?.provider && <Sso again offer={{ ...offer, required: true }} invite={null} resetKey="" refused={refused} />}
        {error && <p role="alert">{error}</p>}
        <button class="secondary" onClick={() => void call('/logout', {}).then(refresh, () => setError(t('auth.AuthGate.couldnt_sign_out_try_again')))}>{t('auth.AuthGate.sign_out')}</button>
      </section>
    </>
  );

  if (invite && invitation === null && !setup) return show(
    <>
      <section>
        <span class="wordmark" aria-label={t('auth.AuthGate.gesso')}>{t('auth.AuthGate.gesso_2')}<i /></span>
        <h1>{t('auth.AuthGate.invitation_over')}</h1>
        <p>{t('auth.AuthGate.invitation_over_why')}</p>
        <button class="secondary" onClick={() => location.assign('/editor/')}>{t('auth.AuthGate.sign_in')}</button>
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
        <span class="wordmark" aria-label={t('auth.AuthGate.gesso')}>{t('auth.AuthGate.gesso_2')}<i /></span>
        <h1>{invite ? joining : t('auth.AuthGate.welcome_back')}</h1>
        {invitation && <p>{invitedAs(invitation)}</p>}
        {sso || <p role="status">{t('auth.AuthGate.loading')}</p>}
        {error && <p role="alert">{error}</p>}
      </section>
    </>
  );

  if ((passkey || recover) && !create) return show(
    <>
      <section>
        <span class="wordmark" aria-label={t('auth.AuthGate.gesso')}>{t('auth.AuthGate.gesso_2')}<i /></span>
        {passkey ? (
          <>
            <h1>{t('auth.AuthGate.welcome_back')}</h1>
            <p>{t('auth.AuthGate.sign_in_with_the_passkey')}</p>
            <button disabled={busy || !passkeyOk} onClick={async () => {
              setBusy(true);
              setError('');
              try {
                await login();
                await refresh();
              } catch (err) {
                if (err instanceof DOMException && err.name === 'NotAllowedError') {
                  setError(t('auth.AuthGate.passkey_request_canceled_or_timed'));
                } else {
                  refused();
                  setError(err instanceof Explained ? err.message : t('auth.AuthGate.couldnt_sign_in_try_the'));
                }
              } finally {
                setBusy(false);
              }
            }}>{busy ? t('auth.AuthGate.waiting_for_your_passkey') : t('auth.AuthGate.sign_in_with_passkey')}</button>
            {!passkeyOk && <p role="alert">{t('auth.AuthGate.open_gesso_in_a_passkey')}</p>}
            {error && <p role="alert">{error}</p>}
            <button type="button" class="secondary" disabled={busy} onClick={() => { setPasskey(false); setError(''); }}>{t('auth.AuthGate.use_email_and_password')}</button>
          </>
        ) : RecoverForm ? (
          <RecoverForm mode="recover" resetKey={resetKey} instead={sso} byMail={status.resetByMail ? email : undefined} refused={refused} back={(as) => {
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
          <p role="status">{t('auth.AuthGate.loading')}</p>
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
      const problem = passwordProblem(password);
      if (problem) return errors.fail(fieldProblem('password', problem));
      // Whoever sees it types it once.
      if (!shown && password !== confirm) return errors.fail(fieldProblem('confirm', t('auth.AuthGate.passwords_do_not_match')));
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
        errors.fail(Error(t('auth.AuthGate.couldnt_join_try_again_or')));
      } else if (setup) {
        errors.fail(Error(t('auth.AuthGate.couldnt_create_your_account_check')));
      } else if (code) {
        setCode('');
        errors.fail(fieldProblem('code', t('auth.AuthGate.that_code_didnt_work_wait')));
      } else {
        errors.fail(fieldProblem('password', t('auth.AuthGate.couldnt_sign_in_check_your')));
      }
    } finally {
      setBusy(false);
    }
  };

  return show(
    <>
      {/* Accounts made before emails were asked for sign in with their name. */}
      <form onSubmit={run} noValidate={!create}>
        {/* First: whoever needs it cannot read the rest. */}
        {own && code === undefined && <button type="button" class="secondary auth-language" lang={own.tag} disabled={busy}
          onClick={() => speak(own.tag, invite ? `/editor/?invite=${encodeURIComponent(invite)}` : undefined)}>{own.offer}</button>}
        <span class="wordmark" aria-label={t('auth.AuthGate.gesso')}>{t('auth.AuthGate.gesso_2')}<i /></span>
        <h1>{setup ? t('auth.AuthGate.create_the_owner_account') : invite ? joining : t('auth.AuthGate.welcome_back')}</h1>
        <p>{setup ? t('auth.AuthGate.youll_manage_this_site_and')
          : invite ? <>{invitation && <>{invitedAs(invitation)}{' '}</>}{t('auth.AuthGate.choose_a_name_email_and')}</>
          : code !== undefined ? t('auth.AuthGate.enter_the_six_digits_your')
          : t('auth.AuthGate.sign_in_with_the_email')}</p>
        {code === undefined && sso}
        {code !== undefined ? <label>
          {t('auth.AuthGate.code')}
          <input key="code" autoComplete="one-time-code" autoCapitalize="none" spellcheck={false} value={code} maxLength={64} required autoFocus
            disabled={busy} onInput={(e) => setCode(e.currentTarget.value)} {...errors.at('code')} />
          {errors.note('code')}
        </label> : <>
        {create && (
          <label>
            {t('auth.AuthGate.your_name')}
            <input autoComplete="name" value={name} maxLength={64} required
              disabled={busy} onInput={(e) => setName(e.currentTarget.value)} />
          </label>
        )}
        <label>
          {t('auth.AuthGate.email')}
          <input type="email" autoComplete="username" value={email} maxLength={254} required
            disabled={busy} onInput={(e) => setEmail(e.currentTarget.value)} />
        </label>
        <PasswordField label={create ? t('auth.AuthGate.new_password') : t('auth.AuthGate.password')} shown={shown} show={showPassword}
          autoComplete={create ? 'new-password' : 'current-password'} value={password} disabled={busy}
          onInput={(e) => setPassword(e.currentTarget.value)}
          {...errors.at('password', create ? 'password-hint' : undefined)}>
          {!create && errors.note('password')}
        </PasswordField>
        </>}
        {create && (
          <>
            {errors.note('password') ?? <small id="password-hint">{t('auth.passwordRule.short')}</small>}
            {!shown && <label>
              {t('auth.AuthGate.confirm_password')}
              <input type="password" autoComplete="new-password" value={confirm} required
                disabled={busy} onInput={(e) => setConfirm(e.currentTarget.value)} {...errors.at('confirm')} />
            </label>}
            {errors.note('confirm')}
          </>
        )}
        {needsSetupToken && (
          <label>
            {t('auth.AuthGate.setup_token')}
            <input autoComplete="off" value={setupToken} maxLength={256} required
              disabled={busy} onInput={(e) => setSetupToken(e.currentTarget.value)} />
          </label>
        )}
        <button type="submit" disabled={busy || (create && !name.trim()) || !email.trim() || !password
          || (needsSetupToken && !setupToken.trim()) || code?.trim() === ''}>
          {busy ? t('auth.AuthGate.please_wait') : create ? t('auth.AuthGate.create_account') : t('auth.AuthGate.sign_in')}
        </button>
        {code !== undefined ? (
          <button type="button" class="secondary" disabled={busy}
            onClick={() => { errors.clear(); setCode(undefined); }}>{t('auth.AuthGate.back')}</button>
        ) : !create && (
          <>
            <button type="button" class="secondary" disabled={busy}
              onClick={() => { errors.clear(); setPasskey(true); }}>{t('auth.AuthGate.sign_in_with_a_passkey')}</button>
            <button type="button" class="secondary" disabled={busy}
              onClick={() => { errors.clear(); setRecover(true); }}>{status.resetByMail ? t('auth.AuthGate.forgot_your_password') : t('auth.AuthGate.use_a_recovery_key')}</button>
          </>
        )}
        {setup && <button type="button" class="secondary" disabled={busy} onClick={() => { errors.clear(); setMoving(true); }}>{t('auth.AuthGate.move_a_site_here_from')}</button>}
        {error && <p role="alert">{error}</p>}
        {errors.rest()}
        <p class="auth-note">{create
          ? t('auth.AuthGate.you_can_add_a_passkey')
          : code !== undefined ? t('auth.AuthGate.lost_your_phone_and_your')
          : t('auth.AuthGate.new_here_ask_the_site')}</p>
      </form>
    </>
  );
}
