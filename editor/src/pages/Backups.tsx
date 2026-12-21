import { useEffect, useRef, useState } from 'preact/hooks';
import { Button, Table } from '../ui/controls';
import {
  createBackup,
  downloadBackup,
  formatBytes,
  listBackups,
  verifyBackup,
  type Backup,
  type RestoreHelp,
} from './backupsApi';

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
      setError(cause instanceof Error ? cause.message : 'The request failed.');
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => { void run(refresh); }, []);

  return <section class="settings-panel">
    <header class="settings-toolbar">
      <p>Download a consistent SQLite snapshot plus media. Restore from the command line after stopping Gesso.</p>
      <Button variant="primary" disabled={busy} onClick={() => void run(async () => {
        const created = await createBackup();
        setRows((current) => [created, ...(current ?? []).filter((row) => row.id !== created.id)]);
        await downloadBackup(created.id);
        setNotice('Backup downloaded.');
      })}>{busy ? 'Working…' : 'Create & Download Backup'}</Button>
    </header>
    {error && <p role="alert">{error} {!rows && <Button onClick={() => void run(refresh)}>Retry</Button>}</p>}
    {notice && <p role="status">{notice}</p>}
    <section class="settings-card">
      <h2>Recent backups</h2>
      {!rows && busy && <p role="status">Loading backups…</p>}
      {rows?.length === 0 && <p>No backups on this server yet.</p>}
      {rows && rows.length > 0 && <Table caption="Recent backups">
        <thead><tr><th scope="col">Created</th><th scope="col">File</th><th scope="col">Size</th><th scope="col">Download</th></tr></thead>
        <tbody>{rows.map((row) => <tr key={row.id}>
          <td><time dateTime={new Date(row.createdAt).toISOString()}>{when(row.createdAt)}</time></td>
          <td><code>{row.filename}</code></td>
          <td>{formatBytes(row.bytes)}</td>
          <td><Button disabled={busy} onClick={() => void run(async () => {
            await downloadBackup(row.id);
            setNotice('Backup downloaded.');
          })}>Download</Button></td>
        </tr>)}</tbody>
      </Table>}
    </section>
    {restore && <section class="settings-card">
      <h2>Restore</h2>
      <p>{restore.stop}</p>
      <pre><code>{restore.command}</code></pre>
      <p>Use the same <code>--data-dir</code> as this process ({restore.dataDir}). Gesso does not restore from the browser.</p>
    </section>}
    <section class="settings-card">
      <h2>Verify an archive</h2>
      <p>Check checksums without replacing anything. Use this before you restore.</p>
      <input ref={file} class="sr-only" type="file" accept=".tar.gz,application/gzip" aria-label="Backup archive"
        onChange={(event) => {
          const archive = event.currentTarget.files?.[0];
          event.currentTarget.value = '';
          if (!archive) return;
          void run(async () => {
            const report = await verifyBackup(archive);
            setNotice('Archive is valid · ' + report.files + ' files · ' + formatBytes(report.bytes) + '.');
          });
        }} />
      <Button disabled={busy} onClick={() => file.current?.click()}>Choose archive…</Button>
    </section>
  </section>;
}
