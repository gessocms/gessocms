import { describe, expect, it, vi } from 'vitest';
import {
  backupDownloadHref,
  createBackup,
  downloadBackup,
  formatBytes,
  isBackup,
  isBackupList,
  keepRecent,
  listBackups,
  verifyBackup,
} from './backupsApi';

const backup = { id: 'gesso-10', filename: 'gesso-10.tar.gz', createdAt: 10, bytes: 2048, lost: 0, lostNames: [] };
const list = {
  keep: 20,
  nightly: { on: true, held: false, problem: null, bytes: 0 },
  backups: [backup],
  restore: { stop: 'Stop first.', command: 'gesso restore --data-dir ./data ./gesso-<timestamp>.tar.gz', dataDir: './data' },
};

describe('backup shapes', () => {
  it('accepts editor archives and restore help', () => {
    expect(isBackup(backup)).toBe(true);
    expect(isBackupList(list)).toBe(true);
    expect(formatBytes(2048)).toBe('2 KB');
  });

  it('rejects path-like ids', () => {
    expect(isBackup({ ...backup, id: '../gesso.db' })).toBe(false);
    expect(isBackup({ ...backup, id: 'gesso-10.tar.gz' })).toBe(false);
    expect(isBackupList({ backups: [backup] })).toBe(false);
    expect(isBackupList({ ...list, keep: undefined })).toBe(false);
    expect(isBackup({ ...backup, id: 'gesso-10-key', withKey: true })).toBe(true);
    expect(isBackup({ ...backup, id: 'gesso-10-nightly', nightly: true })).toBe(true);
  });
});

describe('backup client', () => {
  it('lists and creates with CSRF', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_url: RequestInfo | URL, init?: RequestInit) => {
        if (!init?.method || init.method === 'GET') return new Response(JSON.stringify(list));
        expect(init.method).toBe('POST');
        expect((init.headers as Record<string, string>)['x-csrf-token']).toBe('tok');
        return new Response(JSON.stringify(backup), { status: 201 });
      }),
    );
    expect((await listBackups('gesso_csrf=tok')).backups[0]?.id).toBe('gesso-10');
    expect((await createBackup('gesso_csrf=tok')).filename).toBe('gesso-10.tar.gz');
    vi.unstubAllGlobals();
  });

  it('downloads through a same-origin attachment link and verifies multipart', async () => {
    const clicks: string[] = [];
    expect(backupDownloadHref('gesso-10')).toBe('/api/editor/backups/gesso-10');
    downloadBackup('gesso-10', 'gesso-10.tar.gz', (href, name) => clicks.push(href + ' ' + name));
    expect(clicks).toEqual(['/api/editor/backups/gesso-10 gesso-10.tar.gz']);
    expect(() => backupDownloadHref('../x')).toThrow();
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_input: RequestInfo | URL, init?: RequestInit) => {
        expect(init?.body).toBeInstanceOf(FormData);
        return new Response(JSON.stringify({ ok: true, createdAt: 10, files: 2, bytes: 9, lost: 0, lostNames: [] }));
      }),
    );
    const report = await verifyBackup(new File(['gz'], 'gesso-10.tar.gz'), 'gesso_csrf=tok');
    expect(report.files).toBe(2);
    vi.unstubAllGlobals();
  });

  it('keeps as many rows as the server after create', () => {
    const rows = Array.from({ length: 20 }, (_, i) => ({
      ...backup,
      id: `gesso-${i + 1}`,
      filename: `gesso-${i + 1}.tar.gz`,
      createdAt: i + 1,
    }));
    const created = { ...backup, id: 'gesso-99', filename: 'gesso-99.tar.gz', createdAt: 99 };
    const next = keepRecent(rows, created, 20);
    expect(next).toHaveLength(20);
    expect(next[0]?.id).toBe('gesso-99');
    expect(next.at(-1)?.id).toBe('gesso-19');
    // Those of the server neither count nor go.
    const nights = rows.map((row, at) => ({ ...row, nightly: at > 1 }));
    expect(keepRecent(nights, created, 2).map((row) => row.id)).toEqual(['gesso-99', nights[0]!.id, ...nights.slice(2).map((row) => row.id)]);
  });
});
