import { csrfFromCookie } from '../api/csrf';
import { isRecord } from '../state/guards';
import { formatBytes } from '../ui/bytes';
import { t } from '../words';

export { formatBytes };

export interface Backup {
  id: string;
  filename: string;
  createdAt: number;
  bytes: number;
  /** Has the key to the saved passwords in it. */
  withKey?: boolean;
  /** The server made it by itself. */
  nightly?: boolean;
  /** The pictures and files are not in it. */
  databaseOnly?: boolean;
  /** Pictures and files that belong to it and are not on this server any more, and the names of the first. */
  lost: number;
  lostNames: string[];
}

const ID = /^gesso-\d+(-key|-nightly)?$/;

/** The backups that the server makes by itself. */
export interface Nightly {
  on: boolean;
  /** Whoever runs the server does not want them. */
  held: boolean;
  problem: 'space' | 'failed' | null;
  /** What all of them take on the disk. `null` where the server cannot tell. */
  bytes: number | null;
  /** The newest one lacks the pictures. */
  withoutPictures: boolean;
}

export interface RestoreHelp {
  stop: string;
  command: string;
  dataDir: string;
}

export interface BackupList {
  backups: Backup[];
  restore: RestoreHelp;
  /** How many of them stay on this server. */
  keep: number;
  nightly: Nightly;
  /** Why the last backup that somebody restored is not in place. */
  problem?: string | null;
}

export interface VerifyReport {
  ok: boolean;
  createdAt: number;
  files: number;
  bytes: number;
  /** Missing or damaged. The rest can be put in place. */
  lost: number;
  lostNames: string[];
  databaseOnly: boolean;
}

export function isBackup(v: unknown): v is Backup {
  return (
    isRecord(v) &&
    typeof v.id === 'string' &&
    ID.test(v.id) &&
    typeof v.filename === 'string' &&
    typeof v.createdAt === 'number' &&
    typeof v.bytes === 'number' &&
    Number.isFinite(v.bytes) &&
    v.bytes >= 0 &&
    typeof v.lost === 'number' &&
    Array.isArray(v.lostNames)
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
  return isRecord(v) && Array.isArray(v.backups) && v.backups.every(isBackup) && isRestoreHelp(v.restore) && typeof v.keep === 'number' && isRecord(v.nightly) && typeof v.nightly.on === 'boolean';
}

export function isVerifyReport(v: unknown): v is VerifyReport {
  return (
    isRecord(v) &&
    v.ok === true &&
    typeof v.createdAt === 'number' &&
    typeof v.files === 'number' &&
    typeof v.bytes === 'number' &&
    typeof v.lost === 'number' &&
    Array.isArray(v.lostNames)
  );
}

async function failure(res: Response): Promise<Error> {
  const body: unknown = await res.json().catch(() => null);
  if (isRecord(body) && typeof body.message === 'string' && body.message) return new Error(body.message);
  return new Error(t('pages.backupsApi.that_didnt_work_try_again'));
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

export function backupDownloadHref(id: string): string {
  if (!ID.test(id)) throw new Error(t('pages.backupsApi.unexpected_response_from_the_server'));
  return '/api/editor/backups/' + encodeURIComponent(id);
}

/** Those of the server count for themselves. */
export function keepRecent(rows: Backup[] | undefined, created: Backup, cap: number): Backup[] {
  const others = (rows ?? []).filter((row) => row.id !== created.id);
  const gone = new Set(others.filter((row) => !row.nightly).slice(Math.max(0, cap - 1)));
  return [created, ...others.filter((row) => !gone.has(row))];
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

