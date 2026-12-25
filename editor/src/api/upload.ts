import { t } from '../words';
import { ofForm } from './said';

export interface Upload {
  signal?: AbortSignal;
  /** How much has left this computer, from 0 to 1. */
  onProgress?: (part: number) => void;
}

/** Send a form to the editor API. fetch() does not say how far an upload is. */
export const sendForm = (
  path: string,
  body: FormData,
  headers: Record<string, string>,
  { signal, onProgress }: Upload,
): Promise<Response> =>
  new Promise((resolve, reject) => {
    const aborted = () => reject(new DOMException(t('api.upload.cancelled'), 'AbortError'));
    if (signal?.aborted) return aborted();
    const xhr = new XMLHttpRequest();
    xhr.open('POST', '/api/editor' + path);
    for (const [name, value] of Object.entries(headers)) xhr.setRequestHeader(name, value);
    xhr.upload.onprogress = (event) => event.lengthComputable && onProgress?.(event.loaded / event.total);
    // A status outside this range is no answer that a Response can hold.
    xhr.onload = () => resolve(ofForm(new Response(xhr.status === 204 ? null : xhr.responseText, { status: Math.max(200, xhr.status) }), path));
    xhr.onerror = () => reject(new Error(t('api.upload.the_connection_was_lost_check')));
    xhr.onabort = aborted;
    signal?.addEventListener('abort', () => xhr.abort(), { once: true });
    xhr.send(body);
  });
