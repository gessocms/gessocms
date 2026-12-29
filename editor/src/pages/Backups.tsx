import { messageOf } from '../api/message';
import { useEffect, useRef, useState } from 'preact/hooks';
import { Button, Table } from '../ui/controls';
import {
  backupDownloadHref,
  createBackup,
  downloadBackup,
  formatBytes,
  keepRecent,
  listBackups,
  verifyBackup,
  type Backup,
  type Nightly,
  type RestoreHelp,
} from './backupsApi';
import { lostText } from '../auth/lacks';
import { readable } from '../ui/time';
import { LoadError, Problem, startAgain, useScreen } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { HostPart } from './hostParts';
import { can } from '../state/role';
import { t } from '../words';

function RestoreDialog(props: { from: Backup | File; close: () => void }) {
  const { screen, failed } = useScreen<typeof import('./Restore')>(() => {
    const url = './restore.js';
    return import.meta.env.DEV ? import('./Restore') : import(/* @vite-ignore */ url);
  });
  if (failed) return <LoadError retry={startAgain}>{t('pages.Backups.failed')}</LoadError>;
  return screen ? <screen.Restore {...props} /> : null;
}

export function Backups() {
  const file = useRef<HTMLInputElement>(null);
  const archive = useRef<HTMLInputElement>(null);
  const [from, setFrom] = useState<Backup | File>();
  const [rows, setRows] = useState<Backup[]>();
  const [restore, setRestore] = useState<RestoreHelp>();
  const [keep, setKeep] = useState(20);
  const [nightly, setNightly] = useState<Nightly>();
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  async function refresh() {
    const data = await listBackups();
    setRows(data.backups);
    setRestore(data.restore);
    setKeep(data.keep);
    setNightly(data.nightly);
    setProblem(data.problem ?? '');
  }

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await action();
    } catch (cause) {
      setError(messageOf(cause));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => { void run(refresh); }, []);

  return <Screen class="settings-screen" about={t('pages.Backups.download_the_database_and_media')} actions={<Button variant="primary" disabled={busy} onClick={() => void run(async () => {
    const created = await createBackup();
    setRows((current) => keepRecent(current, created, keep));
    downloadBackup(created.id, created.filename);
    setNotice(t('pages.Backups.backup_downloaded'));
  })}>{busy && rows ? t('pages.Backups.working') : t('pages.Backups.create_download_backup')}</Button>}>
    {error && (rows ? <Problem>{error}</Problem> : <LoadError retry={() => void run(refresh)}>{t('pages.Backups.failed')}</LoadError>)}
    {notice && <p role="status">{notice}</p>}
    <section class="settings-card">
      <h2>{t('pages.Backups.recent_backups')}</h2>
      {rows && rows.some((row) => !row.nightly) && <p>{t('pages.Backups.this_server_keeps_the_newest', { keep })}</p>}
      {!rows && busy && <Skeleton label={t('pages.Backups.loading_backups')} />}
      {rows?.length === 0 && <p>{t('pages.Backups.no_backups_on_this_server')}{nightly?.on && !nightly.problem && <> {t('pages.Backups.the_first_one_comes')}</>}</p>}
      {rows && rows.length > 0 && <Table caption={t('pages.Backups.recent_backups')}>
        <thead><tr><th scope="col">{t('pages.Backups.created')}</th><th scope="col">{t('pages.Backups.size')}</th><th scope="col">{t('pages.Backups.download_or_restore')}</th></tr></thead>
        <tbody>{rows.map((row) => <tr key={row.id}>
          <td><time dateTime={new Date(row.createdAt).toISOString()}>{readable(row.createdAt)}</time> <code>{row.filename}</code>{row.withKey && <small> {t('pages.Backups.with_the_key')}</small>}{row.nightly && <small> {t('pages.Backups.made_at_night')}</small>}{row.databaseOnly && <small> {t('pages.Backups.without_the_pictures')}</small>}{row.lost > 0 && <strong class="backup-lost"> {lostText(row)}</strong>}</td>
          <td>{formatBytes(row.bytes)}</td>
          <td class="backup-acts"><a class="g-button" href={backupDownloadHref(row.id)} download={row.filename}>{t('pages.Backups.download')}</a>
            <Button disabled={busy} aria-label={t('pages.Backups.restore_the_backup_from', { created: readable(row.createdAt) })} onClick={() => setFrom(row)}>{t('pages.Backups.restore_2')}</Button></td>
        </tr>)}</tbody>
      </Table>}
    </section>
    {nightly && <HostPart part="Nightly" nightly={nightly} made={() => void run(refresh)} />}
    {restore && <section class="settings-card">
      <h2>{t('pages.Backups.restore')}</h2>
      {problem && <Problem>{problem}</Problem>}
      <p>{t('pages.Backups.choose_restore_beside_a_backup')}</p>
      <input ref={archive} class="sr-only" type="file" accept=".tar.gz,.tgz,application/gzip" aria-label={t('pages.Backups.backup_to_restore')} tabIndex={-1}
        onChange={(event) => {
          const chosen = event.currentTarget.files?.[0];
          event.currentTarget.value = '';
          if (chosen) setFrom(chosen);
        }} />
      <div class="settings-actions"><Button disabled={busy} onClick={() => archive.current?.click()}>{t('pages.Backups.restore_from_a_file')}</Button></div>
      <p>{t('pages.Backups.an_empty_server_takes_a')}</p>
      <details>
        <summary>{t('pages.Backups.on_the_server_with_a')}</summary>
        <p>{restore.stop}</p>
        <pre><code>{restore.command}</code></pre>
        <p>{t('pages.Backups.use_the_same_as_this', { code: <code>--data-dir</code>, dataDir: restore.dataDir })}</p>
      </details>
    </section>}
    <section class="settings-card">
      <h2>{t('pages.Backups.verify_an_archive')}</h2>
      <p>{t('pages.Backups.check_checksums_without_replacing_anythi')}</p>
      <input ref={file} class="sr-only" type="file" accept=".tar.gz,application/gzip" aria-label={t('pages.Backups.backup_archive')}
        onChange={(event) => {
          const archive = event.currentTarget.files?.[0];
          event.currentTarget.value = '';
          if (!archive) return;
          void run(async () => {
            const report = await verifyBackup(archive);
            const valid = t('pages.Backups.archive_is_valid', { files: report.files, size: formatBytes(report.bytes) });
            setNotice(report.databaseOnly ? `${valid} (${t('pages.Backups.without_the_pictures')})` : valid);
            if (report.lost) setError(lostText(report));
          });
        }} />
      <Button disabled={busy} onClick={() => file.current?.click()}>{t('pages.Backups.choose_archive')}</Button>
    </section>
    {from && <RestoreDialog from={from} close={() => setFrom(undefined)} />}
    {can('manageSettings') && <HostPart part="Updates" />}
    {can('manageSettings') && <HostPart part="MoreBackups" made={() => void run(refresh)} />}
  </Screen>;
}
