import { isRecord } from '../state/guards';
import { t } from '../words';
import { Refused } from './send';
import { csrfFromCookie } from './webauthn';

export interface Owner { id: string; name: string; email: string | null; password: boolean; twoFactor: boolean }
/** What is in a backup, for whoever decides about it. */
export interface Report {
  id: string; site: string | null; createdAt: number | null; people: number; files: number; bytes: number;
  from: string | null; passkeysWork: boolean; passkeys: number; key: 'unused' | 'here' | 'missing'; twoFactor: number; owners: Owner[];
  /** Pictures and files that belong to it and are missing or damaged, and the names of the first. */
  lost: number;
  lostNames: string[];
  /** The pictures and files are not in it. */
  databaseOnly: boolean;
  /** Messages of visitors that are here and not in it. */
  messages: number;
}
export const isReport = (v: unknown): v is Report => isRecord(v) && typeof v.id === 'string' && Array.isArray(v.owners);

export const FAILED = t('auth.Arrive.that_didnt_work_try_again');

/** `fetch` does not say how far an upload is, and this one can take long. */
export function uploadBackup(to: string, file: File, progress: (part: number) => void, begun: (stop: () => void) => void, setupToken = ''): Promise<Report> {
  return new Promise((done, fail) => {
    const call = new XMLHttpRequest();
    call.open('POST', to);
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

export const people = (count: number) => t('auth.Arrive.persons', { count });
export const files = (count: number) => t('auth.Arrive.pictures', { count });
