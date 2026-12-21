import { describe, expect, it, vi } from 'vitest';
import {
  createBackup,
  downloadBackup,
  formatBytes,
  isBackup,
  isBackupList,
  listBackups,
  verifyBackup,
} from './backupsApi';

const backup = { id: 'gesso-10', filename: 'gesso-10.tar.gz', createdAt: 10, bytes: 2048 };
const list = {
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

  it('downloads through a blob saver and verifies multipart', async () => {
    const saved: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.endsWith('/verify')) {
          expect(init?.body).toBeInstanceOf(FormData);
          return new Response(JSON.stringify({ ok: true, createdAt: 10, files: 2, bytes: 9 }));
        }
        return new Response(new Blob(['gz']), { status: 200 });
      }),
    );
    await downloadBackup('gesso-10', 'gesso_csrf=tok', fetch, (_blob, name) => saved.push(name));
    expect(saved).toEqual(['gesso-10.tar.gz']);
    await expect(downloadBackup('../x', 'gesso_csrf=tok', fetch, () => {})).rejects.toThrow();
    const report = await verifyBackup(new File(['gz'], 'gesso-10.tar.gz'), 'gesso_csrf=tok');
    expect(report.files).toBe(2);
    vi.unstubAllGlobals();
  });
});
