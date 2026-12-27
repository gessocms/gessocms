import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { uploadMedia, type MediaItem, type MediaLimits } from './api';
import { kindOfFile, sizeOf } from './formats';
import { photoFormat } from './photo';
import { t } from '../words';

export interface UploadJob {
  id: number;
  file: File;
  alt: string;
  /** How much of it is sent, from 0 to 1. */
  sent: number;
  state: 'waiting' | 'sending' | 'failed';
  error: string;
}

/** Why the server would refuse a file, known before anything is sent. */
export function refusal(file: File, limits?: MediaLimits): string {
  const kind = kindOfFile(file);
  if (!kind) return t('media.uploads.the_library_does_not_take');
  if (!file.size) return t('media.uploads.this_file_is_empty');
  // A photo that is made into a JPEG gets another size.
  if (limits && !photoFormat(file) && file.size > limits[kind]) return t('media.uploads.this_file_has_the_limit', { size: sizeOf(file.size), limits: sizeOf(limits[kind]) });
  return '';
}

/** Send files one after the other, so that each can be watched and stopped. */
export function useUploads(limits: MediaLimits | undefined, done: (item: MediaItem) => void) {
  const [jobs, setJobs] = useState<UploadJob[]>([]);
  const last = useRef(0);
  const current = useRef<{ id: number; stop: AbortController } | null>(null);
  const finished = useRef(done);
  finished.current = done;
  const change = (id: number, part: Partial<UploadJob>) =>
    setJobs((all) => all.map((job) => (job.id === id ? { ...job, ...part } : job)));

  useEffect(() => {
    const job = jobs.find((other) => other.state === 'waiting');
    if (!job || current.current) return;
    const { id } = job;
    const stop = new AbortController();
    current.current = { id, stop };
    change(id, { state: 'sending' });
    uploadMedia(job.file, job.alt, { signal: stop.signal, onProgress: (sent) => change(id, { sent }) })
      .then(
        (item) => {
          current.current = null;
          setJobs((all) => all.filter((other) => other.id !== id));
          finished.current(item);
        },
        (cause) => {
          current.current = null;
          if (stop.signal.aborted) setJobs((all) => all.filter((other) => other.id !== id));
          else change(id, { state: 'failed', error: messageOf(cause) });
        },
      );
  }, [jobs]);
  useEffect(() => () => current.current?.stop.abort(), []);

  return {
    jobs,
    busy: jobs.some((job) => job.state !== 'failed'),
    add: (files: File[], alt = '') =>
      setJobs((all) => [
        ...all,
        ...files.map((file): UploadJob => {
          const error = refusal(file, limits);
          return { id: ++last.current, file, alt, sent: 0, state: error ? 'failed' : 'waiting', error };
        }),
      ]),
    retry: (id: number) => change(id, { state: 'waiting', sent: 0, error: '' }),
    /** Stop one that runs, or put away one that failed. */
    remove: (id: number) => {
      if (current.current?.id === id) current.current.stop.abort();
      else setJobs((all) => all.filter((job) => job.id !== id));
    },
  };
}

export type Uploads = ReturnType<typeof useUploads>;

export function UploadList({ uploads }: { uploads: Uploads }) {
  if (!uploads.jobs.length) return null;
  return (
    <ul class="upload-list" aria-label={t('media.uploads.uploads')}>
      {uploads.jobs.map(({ id, file, sent, state, error }) => (
        <li key={id}>
          <span class="upload-name">{file.name}</span>
          {state === 'failed' ? (
            <span role="alert" class="load-error">{error}</span>
          ) : (
            <>
              <progress max={1} value={sent} aria-label={t('media.uploads.upload_of', { name: file.name })} />
              <small>{state === 'waiting' ? t('media.uploads.waiting') : sent < 1 ? t('media.uploads.of', { floor: Math.floor(sent * 100), size: sizeOf(file.size) }) : t('media.uploads.checking_the_file')}</small>
            </>
          )}
          <span class="asset-actions">
            {state === 'failed' && !refusal(file) && (
              <button class="asset-action" type="button" aria-label={t('media.uploads.upload_again', { name: file.name })} onClick={() => uploads.retry(id)}>{t('media.uploads.try_again')}</button>
            )}
            <button class="asset-action" type="button" aria-label={`${state === 'failed' ? t('media.uploads.remove') : t('media.uploads.stop_the_upload_of')} ${file.name}`} onClick={() => uploads.remove(id)}>
              {state === 'failed' ? t('media.uploads.remove') : t('media.uploads.stop')}
            </button>
          </span>
        </li>
      ))}
    </ul>
  );
}
