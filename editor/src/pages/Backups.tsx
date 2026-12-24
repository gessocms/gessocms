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
import { t } from '../words';

const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });

export function Backups() {
  const file = useRef<HTMLInputElement>(null);
  const [rows, setRows] = useState<Backup[]>();
  const [restore, setRestore] = useState<RestoreHelp>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');

  async function refresh() {
    const data = await listBackups();
    setRows(data.backups);
    setRestore(data.restore);
  }

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await action();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : t('pages.Backups.the_request_failed'));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => { void run(refresh); }, []);

  return <section class="settings-panel">
    <header class="settings-toolbar">
      <p>{t('pages.Backups.download_the_database_and_media')}</p>
      <Button variant="primary" disabled={busy} onClick={() => void run(async () => {
        const created = await createBackup();
        setRows((current) => keepRecent(current, created));
        downloadBackup(created.id, created.filename);
        setNotice(t('pages.Backups.backup_downloaded'));
      })}>{busy ? t('pages.Backups.working') : t('pages.Backups.create_download_backup')}</Button>
    </header>
    {error && <p role="alert">{error} {!rows && <Button onClick={() => void run(refresh)}>{t('pages.Backups.retry')}</Button>}</p>}
    {notice && <p role="status">{notice}</p>}
    <section class="settings-card">
      <h2>{t('pages.Backups.recent_backups')}</h2>
      {!rows && busy && <p role="status">{t('pages.Backups.loading_backups')}</p>}
      {rows?.length === 0 && <p>{t('pages.Backups.no_backups_on_this_server')}</p>}
      {rows && rows.length > 0 && <Table caption={t('pages.Backups.recent_backups')}>
        <thead><tr><th scope="col">{t('pages.Backups.created')}</th><th scope="col">{t('pages.Backups.file')}</th><th scope="col">{t('pages.Backups.size')}</th><th scope="col">{t('pages.Backups.download')}</th></tr></thead>
        <tbody>{rows.map((row) => <tr key={row.id}>
          <td><time dateTime={new Date(row.createdAt).toISOString()}>{when(row.createdAt)}</time></td>
          <td><code>{row.filename}</code></td>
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
            setNotice(t('pages.Backups.archive_is_valid') + report.files + ' files · ' + formatBytes(report.bytes) + '.');
          });
        }} />
      <Button disabled={busy} onClick={() => file.current?.click()}>{t('pages.Backups.choose_archive')}</Button>
    </section>
  </section>;
}
