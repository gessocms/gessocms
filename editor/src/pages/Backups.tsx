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
  type RestoreHelp,
} from './backupsApi';
import { readable } from '../ui/time';
import { LoadError, Problem } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { Screen } from '../ui/Screen';
import { HostPart } from './hostParts';
import { can } from '../state/role';
import { t } from '../words';


export function Backups() {
  const file = useRef<HTMLInputElement>(null);
  const [rows, setRows] = useState<Backup[]>();
  const [restore, setRestore] = useState<RestoreHelp>();
  const [keep, setKeep] = useState(20);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  async function refresh() {
    const data = await listBackups();
    setRows(data.backups);
    setRestore(data.restore);
    setKeep(data.keep);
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
      {rows && rows.length > 0 && <p>{t('pages.Backups.this_server_keeps_the_newest', { keep })}</p>}
      {!rows && busy && <Skeleton label={t('pages.Backups.loading_backups')} />}
      {rows?.length === 0 && <p>{t('pages.Backups.no_backups_on_this_server')}</p>}
      {rows && rows.length > 0 && <Table caption={t('pages.Backups.recent_backups')}>
        <thead><tr><th scope="col">{t('pages.Backups.created')}</th><th scope="col">{t('pages.Backups.file')}</th><th scope="col">{t('pages.Backups.size')}</th><th scope="col">{t('pages.Backups.download')}</th></tr></thead>
        <tbody>{rows.map((row) => <tr key={row.id}>
          <td><time dateTime={new Date(row.createdAt).toISOString()}>{readable(row.createdAt)}</time></td>
          <td><code>{row.filename}</code>{row.withKey && <small> {t('pages.Backups.with_the_key')}</small>}</td>
          <td>{formatBytes(row.bytes)}</td>
          <td><a class="g-button" href={backupDownloadHref(row.id)} download={row.filename}>{t('pages.Backups.download')}</a></td>
        </tr>)}</tbody>
      </Table>}
    </section>
    {restore && <section class="settings-card">
      <h2>{t('pages.Backups.restore')}</h2>
      <p>{restore.stop}</p>
      <pre><code>{restore.command}</code></pre>
      <p>{t('pages.Backups.use_the_same_as_this', { code: <code>--data-dir</code>, dataDir: restore.dataDir })}</p>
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
            setNotice(t('pages.Backups.archive_is_valid', { files: report.files, size: formatBytes(report.bytes) }));
          });
        }} />
      <Button disabled={busy} onClick={() => file.current?.click()}>{t('pages.Backups.choose_archive')}</Button>
    </section>
    {can('manageSettings') && <HostPart part="Updates" />}
    {can('manageSettings') && <HostPart part="MoreBackups" made={() => void run(refresh)} />}
  </Screen>;
}
