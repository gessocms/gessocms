import { csrfFromCookie } from '../api/csrf';
import { isRecord } from '../state/guards';
import { t } from '../words';

export interface Backup {
  id: string;
  filename: string;
  createdAt: number;
  bytes: number;
}

export interface RestoreHelp {
  stop: string;
  command: string;
  dataDir: string;
}

export interface BackupList {
  backups: Backup[];
  restore: RestoreHelp;
}

export interface VerifyReport {
  ok: boolean;
  createdAt: number;
  files: number;
  bytes: number;
}

export function isBackup(v: unknown): v is Backup {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    /^gesso-\d+$/.test(v.id) &&
    typeof v.filename === 'string' &&
    typeof v.createdAt === 'number' &&
    typeof v.bytes === 'number' &&
    Number.isFinite(v.bytes) &&
    v.bytes >= 0
  );
}

export function isRestoreHelp(v: unknown): v is RestoreHelp {
  return (
    isRecord(v) &&
    typeof v.stop === 'string' &&
    typeof v.command === 'string' &&
    typeof v.dataDir === 'string'
  );
}

export function isBackupList(v: unknown): v is BackupList {
  return isRecord(v) && Array.isArray(v.backups) && v.backups.every(isBackup) && isRestoreHelp(v.restore);
}

export function isVerifyReport(v: unknown): v is VerifyReport {
  return (
    isRecord(v) &&
    v.ok === true &&
    typeof v.createdAt === 'number' &&
    typeof v.files === 'number' &&
    typeof v.bytes === 'number'
  );
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return bytes + ' B';
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1).replace(/\.0$/, '') + ' KB';
  return (bytes / (1024 * 1024)).toFixed(1).replace(/\.0$/, '') + ' MB';
}

async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string' && body.message) return new Error(body.message);
  if (res.status === 401) return new Error(t('pages.backupsApi.sign_in_again_to_continue'));
  if (res.status === 403) return new Error(t('pages.backupsApi.only_owners_can_manage_backups'));
  return new Error(t('pages.backupsApi.couldnt_complete_that_request_try'));
}

export async function listBackups(cookie = document.cookie, get: typeof fetch = fetch): Promise<BackupList> {
  const res = await get('/api/editor/backups', { headers: { 'x-csrf-token': csrfFromCookie(cookie) } });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isBackupList(data)) throw new Error(t('pages.backupsApi.unexpected_response_from_the_server'));
  return data;
}

export async function createBackup(cookie = document.cookie, post: typeof fetch = fetch): Promise<Backup> {
  const res = await post('/api/editor/backups', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) },
    body: '{}',
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isBackup(data)) throw new Error(t('pages.backupsApi.unexpected_response_from_the_server'));
  return data;
}

export const MAX_STORED_BACKUPS = 20;

export function backupDownloadHref(id: string): string {
  if (!/^gesso-\d+$/.test(id)) throw new Error(t('pages.backupsApi.unexpected_response_from_the_server'));
  return '/api/editor/backups/' + encodeURIComponent(id);
}

export function keepRecent(rows: Backup[] | undefined, created: Backup, cap = MAX_STORED_BACKUPS): Backup[] {
  return [created, ...(rows ?? []).filter((row) => row.id !== created.id)].slice(0, cap);
}

export function downloadBackup(
  id: string,
  filename = id + '.tar.gz',
  click: (href: string, name: string) => void = clickDownload,
): void {
  click(backupDownloadHref(id), filename);
}

function clickDownload(href: string, filename: string): void {
  const link = document.createElement('a');
  link.href = href;
  link.download = filename;
  link.rel = 'noopener';
  link.click();
}

export async function verifyBackup(
  file: File,
  cookie = document.cookie,
  post: typeof fetch = fetch,
): Promise<VerifyReport> {
  const body = new FormData();
  body.set('file', file, file.name);
  const res = await post('/api/editor/backups/verify', {
    method: 'POST',
    headers: { 'x-csrf-token': csrfFromCookie(cookie) },
    body,
  });
  if (!res.ok) throw await failure(res);
  const data: unknown = await res.json();
  if (!isVerifyReport(data)) throw new Error(t('pages.backupsApi.unexpected_response_from_the_server'));
  return data;
}

