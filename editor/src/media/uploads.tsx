import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { uploadMedia, type MediaItem, type MediaLimits } from './api';
import { kindOfFile, sizeOf } from './formats';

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
  if (!kind) return 'The library does not take files of this type.';
  if (!file.size) return 'This file is empty.';
  if (limits && file.size > limits[kind]) return `This file has ${sizeOf(file.size)}. The limit is ${sizeOf(limits[kind])}.`;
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
    <ul class="upload-list" aria-label="Uploads">
      {uploads.jobs.map(({ id, file, sent, state, error }) => (
        <li key={id}>
          <span class="upload-name">{file.name}</span>
          {state === 'failed' ? (
            <span role="alert" class="load-error">{error}</span>
          ) : (
            <>
              <progress max={1} value={sent} aria-label={`Upload of ${file.name}`} />
              <small>{state === 'waiting' ? 'Waiting' : sent < 1 ? `${Math.floor(sent * 100)}% of ${sizeOf(file.size)}` : 'Checking the file…'}</small>
            </>
          )}
          <span class="asset-actions">
            {state === 'failed' && !refusal(file) && (
              <button class="asset-action" type="button" aria-label={`Upload ${file.name} again`} onClick={() => uploads.retry(id)}>Try again</button>
            )}
            <button class="asset-action" type="button" aria-label={`${state === 'failed' ? 'Remove' : 'Stop the upload of'} ${file.name}`} onClick={() => uploads.remove(id)}>
              {state === 'failed' ? 'Remove' : 'Stop'}
            </button>
          </span>
        </li>
      ))}
    </ul>
  );
}
