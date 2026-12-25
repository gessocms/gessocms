import { useEffect, useRef, useState } from 'preact/hooks';
import { formatBytes } from '../ui/bytes';
import { readable } from '../ui/time';
import { LEAVE, useUnsaved } from '../ui/unsaved';
import { fetchStatus } from './api';
import { messageFrom, Refused, send } from './send';
import { csrfFromCookie, isRecord } from './webauthn';
import './arrive.css';
import { t } from '../words';

interface Owner { id: string; name: string; email: string | null; password: boolean; twoFactor: boolean }
interface Report {
  id: string; site: string | null; createdAt: number | null; people: number; files: number; bytes: number;
  from: string | null; passkeysWork: boolean; passkeys: number; key: 'unused' | 'here' | 'missing'; twoFactor: number; owners: Owner[];
}
const isReport = (v: unknown): v is Report => isRecord(v) && typeof v.id === 'string' && Array.isArray(v.owners);

const FAILED = t('auth.Arrive.that_didnt_work_try_again');

/** `fetch` does not say how far an upload is, and this one can take long. */
function upload(file: File, setupToken: string, progress: (part: number) => void, begun: (stop: () => void) => void): Promise<Report> {
  return new Promise((done, fail) => {
    const call = new XMLHttpRequest();
    call.open('POST', '/api/auth/move');
    call.setRequestHeader('content-type', 'application/gzip');
    call.setRequestHeader('x-csrf-token', csrfFromCookie(document.cookie));
    if (setupToken) call.setRequestHeader('x-gesso-setup-token', setupToken);
    call.responseType = 'json';
    call.upload.onprogress = (e) => progress(e.lengthComputable ? e.loaded / e.total : 0);
    call.onload = () => {
      const body: unknown = call.response;
      if (call.status === 200 && isReport(body)) return done(body);
      // A server in front of this one refuses large files in its own words.
      const said = isRecord(body) && typeof body.message === 'string' ? body.message
        : call.status === 413 ? t('auth.Arrive.this_server_does_not_take') : FAILED;
      fail(new Refused(said, call.status, ''));
    };
    call.onerror = () => fail(new Refused(t('auth.Arrive.the_connection_was_interrupted_try'), 0, ''));
    call.onabort = () => fail(new Refused('', 0, ''));
    begun(() => call.abort());
    call.send(file);
  });
}

const people = (count: number) => t('auth.Arrive.persons', { count });
const files = (count: number) => t('auth.Arrive.pictures', { count });

/** Waits until the server has started again with the site that came, or says why it has not. */
async function settled(before: string | undefined): Promise<void> {
  const began = Date.now();
  for (;;) {
    await new Promise((next) => setTimeout(next, 1000));
    const status = await fetchStatus().catch(() => undefined);
    if (status && !status.setupRequired) return;
    // The problem of the time before stands there until the server is away.
    const told = status?.moveProblem;
    if (told && (told !== before || Date.now() - began > 8000)) throw new Refused(told, 0, '');
  }
}

/** A whole site from another server, in place of a new one. */
export function Move({ needsToken, problem, back }: { needsToken: boolean; problem?: string; back: () => void }) {
  const input = useRef<HTMLInputElement>(null);
  const [token, setToken] = useState('');
  const [part, setPart] = useState<number>();
  const [report, setReport] = useState<Report>();
  const [key, setKey] = useState('');
  const [owner, setOwner] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(problem ?? '');
  const stop = useRef<(() => void) | null>(null);
  useUnsaved(busy, LEAVE);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (e) {
      setError(messageFrom(e, FAILED));
    } finally {
      setPart(undefined);
      setBusy(false);
    }
  };
  const bring = (file: File) => run(async () => {
    setPart(0);
    setReport(await upload(file, token.trim(), setPart, (cancel) => { stop.current = cancel; }));
  });
  const settle = () => run(async () => {
    const before = await fetchStatus().then((s) => s.moveProblem, () => undefined);
    const answer = await send('/move/finish', 'POST', FAILED, {
      id: report!.id, key: key.trim() || undefined, owner: owner || undefined, setupToken: token.trim() || undefined,
    });
    await settled(before);
    location.assign(typeof answer.resetKey === 'string' ? '/editor/?reset#' + answer.resetKey : '/editor/');
  });

  if (!report) return <section>
    <span class="wordmark" aria-label={t('auth.Arrive.gesso')}>{t('auth.Arrive.gesso_2')}<i /></span>
    <h1>{t('auth.Arrive.move_a_site_here')}</h1>
    <p>{t('auth.Arrive.bring_everything_from_another_gesso')}</p>
    <ol class="steps">
      <li>{t('auth.Arrive.on_the_other_server_open')}</li>
      <li>{t('auth.Arrive.open_settings_backups_there_and')}</li>
      <li>{t('auth.Arrive.choose_that_file_here')}</li>
    </ol>
    {needsToken && <label>{t('auth.Arrive.setup_token')}
      <input autoComplete="off" value={token} maxLength={256} disabled={busy} onInput={(e) => setToken(e.currentTarget.value)} /></label>}
    <input ref={input} type="file" class="sr-only" accept=".tar.gz,.tgz,application/gzip" aria-label={t('auth.Arrive.backup')} tabIndex={-1} onChange={(e) => {
      const file = e.currentTarget.files?.[0];
      e.currentTarget.value = '';
      if (file) void bring(file);
    }} />
    {part !== undefined && <p role="status">
      {part < 1 ? t('auth.Arrive.uploading', { floor: Math.floor(part * 100) }) : t('auth.Arrive.checking_the_backup')}
      <progress aria-label={t('auth.Arrive.upload')} max={1} value={part < 1 ? part : undefined} />
    </p>}
    <button disabled={busy || (needsToken && !token.trim())} onClick={() => input.current?.click()}>{busy ? t('auth.Arrive.please_wait') : t('auth.Arrive.choose_a_backup')}</button>
    {part !== undefined && part < 1 && <button class="secondary" onClick={() => stop.current?.()}>{t('auth.Arrive.stop')}</button>}
    {error && <p role="alert">{error}</p>}
    {!busy && <button class="secondary" onClick={back}>{t('auth.Arrive.start_a_new_site')}</button>}
  </section>;

  const canSignIn = report.owners.some((o) => o.password && (!o.twoFactor || report.key !== 'missing' || !!key.trim()));
  return <form onSubmit={(e) => { e.preventDefault(); void settle(); }}>
    <span class="wordmark" aria-label={t('auth.Arrive.gesso')}>{t('auth.Arrive.gesso_2')}<i /></span>
    <h1>{t('auth.Arrive.move_here', { site: report.site ?? t('auth.Arrive.this_site') })}</h1>
    <ul class="steps">
      {report.createdAt && <li>{report.from ? t('auth.Arrive.backup_from_made', { from: report.from, createdAt: readable(report.createdAt) }) : t('auth.Arrive.backup_made', { createdAt: readable(report.createdAt) })}</li>}
      <li>{people(report.people)}, {files(report.files)}, {formatBytes(report.bytes)}</li>
      <li>{t('auth.Arrive.passwords_keep_working')}</li>
      {report.passkeys > 0 && <li>{report.passkeysWork ? t('auth.Arrive.passkeys_keep_working') : t('auth.Arrive.passkeys_do_not_work_at')}</li>}
      <li>{t('auth.Arrive.connected_hosts_webhooks_and_mail')}</li>
    </ul>
    {report.key === 'missing' && <label>{t('auth.Arrive.key_of_the_other_server')}
      <input type="password" autoComplete="off" value={key} maxLength={512} disabled={busy} onInput={(e) => { setKey(e.currentTarget.value); setError(''); }} />
      <small>{t('auth.Arrive.the_passwords_for_mail_hosts_2')}
        {report.twoFactor > 0 && !key.trim() && <> {t('auth.Arrive.without_it_two_step_sign')}</>}</small>
    </label>}
    <label>{t('auth.Arrive.new_password_for')}
      <select value={owner} disabled={busy} required={!canSignIn} onChange={(e) => { setOwner(e.currentTarget.value); setError(''); }}>
        <option value="">{canSignIn ? t('auth.Arrive.nobody') : t('auth.Arrive.choose_an_owner')}</option>
        {report.owners.map((o) => <option key={o.id} value={o.id}>{o.name}{o.email && ` (${o.email})`}</option>)}
      </select>
      <small>{canSignIn ? t('auth.Arrive.only_if_you_do_not') : t('auth.Arrive.no_owner_of_this_site')}</small>
    </label>
    {error && <p role="alert">{error}</p>}
    <button type="submit" disabled={busy}>{busy ? t('auth.Arrive.moving_in_this_can_take') : t('auth.Arrive.move_it_here')}</button>
    {!busy && <button type="button" class="secondary" onClick={() => { setReport(undefined); setKey(''); setOwner(''); setError(''); }}>{t('auth.Arrive.choose_another_backup')}</button>}
  </form>;
}

interface Offer { name: string; reason: string; level: string; until: number; madeBy: string | null; site: string | null }
const isOffer = (v: unknown): v is Offer => isRecord(v) && typeof v.name === 'string' && typeof v.until === 'number';

/** The page behind a link for support. */
export function Enter({ token }: { token: string }) {
  const [offer, setOffer] = useState<Offer>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const failed = t('auth.Arrive.this_link_does_not_work');
  useEffect(() => {
    void send('/support/look', 'POST', failed, { token }).then((v) => (isOffer(v) ? setOffer(v) : setError(failed)), (e) => {
      setError(e instanceof Refused && e.status === 429 ? e.message : failed);
    });
  }, []);
  const site = offer?.site ?? t('auth.Arrive.this_site');
  return <section>
    <span class="wordmark" aria-label={t('auth.Arrive.gesso')}>{t('auth.Arrive.gesso_2')}<i /></span>
    <h1>{offer ? t('auth.Arrive.help_with', { site }) : t('auth.Arrive.access_for_support')}</h1>
    {offer && <>
      <p>{offer.madeBy ? t('auth.Arrive.lets_you_in_2', { madeBy: offer.madeBy, name: offer.name, reason: offer.reason }) : t('auth.Arrive.an_owner_lets_you_in', { name: offer.name, reason: offer.reason })}</p>
      <p>{offer.level === 'change' ? t('auth.Arrive.you_can_look_at_everything') : t('auth.Arrive.you_can_look_at_everything_2')}{' '}
        {t('auth.Arrive.your_access_ends_what_you', { until: readable(offer.until) })}</p>
      <button disabled={busy} onClick={async () => {
        setBusy(true);
        setError('');
        try {
          await send('/support/enter', 'POST', failed, { token });
          location.replace('/editor/');
        } catch (e) {
          setError(messageFrom(e, failed));
          setBusy(false);
        }
      }}>{busy ? t('auth.Arrive.please_wait') : t('auth.Arrive.come_in')}</button>
    </>}
    {!offer && !error && <p role="status">{t('auth.Arrive.loading')}</p>}
    {error && <p role="alert">{error}</p>}
  </section>;
}
