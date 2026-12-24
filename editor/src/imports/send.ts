import { csrfFromCookie } from '../api/csrf';
import { RequestError } from '../api/request';
import { sendForm, type Upload } from '../api/upload';
import { isRecord } from '../state/guards';
import { ofSite, type Job } from './api';
import { t } from '../words';

export async function startFile(site: string, file: File, address: string, upload: Upload): Promise<Job> {
  const body = new FormData();
  if (address.trim()) body.set('site_url', address.trim());
  body.set('file', file, file.name);
  const res = await sendForm(ofSite(site), body, { 'x-csrf-token': csrfFromCookie(document.cookie) }, upload);
  const answer: unknown = await res.json().catch(() => null);
  if (res.ok && isRecord(answer) && typeof answer.id === 'string') return answer as unknown as Job;
  const text = (key: string) => (isRecord(answer) && typeof answer[key] === 'string' ? answer[key] : '');
  throw new RequestError(text('message') || t('imports.send.the_file_could_not_be'), res.status, text('error'), text('field'));
}
