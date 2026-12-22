import { csrfFromCookie } from './csrf';

export interface Upload {
  signal?: AbortSignal;
  /** How much has left this computer, from 0 to 1. */
  onProgress?: (part: number) => void;
}

/** Send a form to the editor API. fetch() does not say how far an upload is. */
export const sendForm = (path: string, body: FormData, { signal, onProgress }: Upload): Promise<Response> =>
  new Promise((resolve, reject) => {
    const aborted = () => reject(new DOMException('Cancelled', 'AbortError'));
    if (signal?.aborted) return aborted();
    const xhr = new XMLHttpRequest();
    xhr.open('POST', '/api/editor' + path);
    xhr.setRequestHeader('x-csrf-token', csrfFromCookie(document.cookie));
    xhr.upload.onprogress = (event) => event.lengthComputable && onProgress?.(event.loaded / event.total);
    // A status outside this range is no answer that a Response can hold.
    xhr.onload = () => resolve(new Response(xhr.status === 204 ? null : xhr.responseText, { status: Math.max(200, xhr.status) }));
    xhr.onerror = () => reject(new Error('The connection was lost. Check it and try again.'));
    xhr.onabort = aborted;
    signal?.addEventListener('abort', () => xhr.abort(), { once: true });
    xhr.send(body);
  });
