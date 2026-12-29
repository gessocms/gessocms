import { useEffect, useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { lostText } from '../auth/lacks';
import { FAILED, files, isReport, people, uploadBackup, type Report } from '../auth/upload';
import { Refused } from '../auth/send';
import { isRecord } from '../state/guards';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { Skeleton } from '../ui/kit';
import { Problem } from '../ui/loaded';
import { readable } from '../ui/time';
import { LEAVE, useUnsaved } from '../ui/unsaved';
import { t } from '../words';
import { formatBytes, type Backup } from './backupsApi';
import { refusal, useProof } from './ownerProof';
import './host.css';

/** The start of the server that answers, and why the last backup is not in place. Nobody is signed in once one is. */
async function look(): Promise<'restored' | { run: string; problem: string }> {
  const res = await fetch('/api/editor/backups');
  if (res.status === 401) return 'restored';
  const body: unknown = res.ok ? await res.json() : null;
  if (!isRecord(body) || typeof body.run !== 'string') throw new Error();
  return { run: body.run, problem: typeof body.problem === 'string' ? body.problem : '' };
}

/** Until the server has started again. It says why when it is as it was before. */
async function started(run: string): Promise<void> {
  for (;;) {
    await new Promise((next) => setTimeout(next, 1000));
    // It does not answer while it changes the files.
    const now = await look().catch(() => undefined);
    if (now === 'restored') return;
    if (now && now.run !== run) throw new Refused(now.problem || FAILED, 0, '');
  }
}

/** Put a backup in place of the site: what is in it, what happens, and a proof that it is an owner who asks. */
export function Restore({ from, close }: { from: Backup | File; close: () => void }) {
  const [report, setReport] = useState<Report>();
  const [part, setPart] = useState<number>();
  const [key, setKey] = useState('');
  const [owner, setOwner] = useState('');
  const [busy, setBusy] = useState(false);
  const [away, setAway] = useState(false);
  const [error, setError] = useState('');
  const stop = useRef<(() => void) | null>(null);
  const proof = useProof();
  const unsaved = useUnsaved(busy, LEAVE);

  const open = async () => {
    setError('');
    try {
      if (from instanceof File) {
        setPart(0);
        setReport(await uploadBackup('/api/editor/backups/restore/file', from, setPart, (cancel) => { stop.current = cancel; }));
      } else {
        const found: unknown = await request('/backups/restore/look', { method: 'POST', body: { backup: from.id } });
        if (!isReport(found)) throw new Refused(FAILED, 0, '');
        setReport(found);
      }
    } catch (cause) {
      setError(refusal(cause));
    }
    setPart(undefined);
  };
  useEffect(() => {
    void open();
    return () => stop.current?.();
  }, []);

  const restore = async () => {
    setBusy(true);
    setError('');
    try {
      const done = await request<{ resetKey: string | null; run: string }>('/backups/restore', {
        method: 'POST', body: { id: report!.id, key: key.trim() || undefined, owner: owner || undefined, proof: await proof.prove() },
      });
      setAway(true);
      await started(done.run);
      unsaved.done();
      location.assign(done.resetKey ? '/editor/?reset#' + done.resetKey : '/editor/');
    } catch (cause) {
      setError(refusal(cause));
      setAway(false);
      setBusy(false);
    }
  };

  const canSignIn = !!report?.owners.some((one) => one.password && (!one.twoFactor || report.key !== 'missing' || !!key.trim()));
  return <Dialog title={t('pages.Restore.restore_this_backup')} onDismiss={() => { if (!busy) close(); }}>
    {!report && !error && (part === undefined ? <Skeleton label={t('auth.Arrive.checking_the_backup')} /> : <>
      <p role="status">{part < 1 ? t('auth.Arrive.uploading', { floor: Math.floor(part * 100) }) : t('auth.Arrive.checking_the_backup')}
        <progress aria-label={t('auth.Arrive.upload')} max={1} value={part < 1 ? part : undefined} /></p>
    </>)}
    {!report && <>
      {error && <Problem retry={from instanceof File ? undefined : () => void open()}>{error}</Problem>}
      <div class="confirm-actions"><Button onClick={close}>{t('pages.Host.cancel')}</Button></div>
    </>}
    {report && away && <p role="status">{t('pages.Restore.the_server_starts_again')}</p>}
    {report && !away && <form class="settings-fields owner-proof" onSubmit={(e) => { e.preventDefault(); void restore(); }}>
      <p><strong>{report.site}</strong> {report.createdAt && <>{t('auth.Arrive.backup_made', { createdAt: readable(report.createdAt) })}. </>}
        {people(report.people)}{report.files > 0 && <>, {files(report.files)}, {formatBytes(report.bytes)}</>}.</p>
      <ul class="restore-says">
        <li>{report.databaseOnly ? t('pages.Restore.all_but_the_pictures') : t('pages.Restore.the_whole_site_goes_back')}</li>
        {report.messages > 0 && <li>{t('pages.Restore.messages_go_too', { count: report.messages })}</li>}
        <li>{t('pages.Restore.first_the_site_as_it_is')}</li>
        {report.lost > 0 && <li><strong>{lostText(report)}</strong></li>}
        <li>{t('pages.Restore.everybody_signs_in_again')}</li>
        {report.passkeys > 0 && !report.passkeysWork && <li>{t('auth.Arrive.passkeys_do_not_work_at')}</li>}
      </ul>
      {report.key === 'missing' && <label>{t('pages.Restore.key_of_the_server_that_made')}
        <Input type="password" autocomplete="off" value={key} maxLength={512} disabled={busy} onInput={(e) => setKey(e.currentTarget.value)} />
        <small>{t('auth.Arrive.the_passwords_for_mail_hosts_2')}
          {report.twoFactor > 0 && !key.trim() && <> {t('auth.Arrive.without_it_two_step_sign')}</>}</small></label>}
      <label>{t('auth.Arrive.new_password_for')}
        <Select value={owner} disabled={busy} required={!canSignIn} onChange={(e) => setOwner(e.currentTarget.value)}>
          <option value="">{canSignIn ? t('auth.Arrive.nobody') : t('auth.Arrive.choose_an_owner')}</option>
          {report.owners.map((one) => <option key={one.id} value={one.id}>{one.name}{one.email && ` (${one.email})`}</option>)}
        </Select>
        <small>{canSignIn ? t('pages.Restore.only_if_no_owner_knows') : t('auth.Arrive.no_owner_of_this_site')}</small></label>
      {proof.field}
      {error && <Problem>{error}</Problem>}
      <div class="settings-actions">
        <Button disabled={busy} onClick={close}>{t('pages.Host.cancel')}</Button>
        <Button type="submit" variant="danger" disabled={busy}>{busy ? t('pages.Host.please_wait') : t('pages.Restore.restore_it')}</Button>
      </div>
    </form>}
  </Dialog>;
}
