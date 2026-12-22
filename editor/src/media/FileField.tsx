import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { getMedia, type MediaItem } from './api';
import { formatName, lengthOf, sizeOf, type MediaKind } from './formats';
import { loadMediaPicker } from './load';
import { Thumb } from './Thumb';
import './file-field.css';

type Picker = typeof import('./MediaPicker').MediaPicker;

export interface FileFieldProps {
  label: string;
  /** Id of a file in the library. */
  value: string | null;
  onChange: (id: string | null, file?: MediaItem) => void;
  /** Take only files of this kind. */
  kind?: MediaKind;
  required?: boolean;
  disabled?: boolean;
  error?: string | null;
}

/** One file from the media library, for an item field of the type file or image. */
export function FileField({ label, value, onChange, kind, required, disabled, error }: FileFieldProps) {
  const id = useId();
  const [file, setFile] = useState<MediaItem | null>();
  const [failed, fail] = useState('');
  const [attempt, retry] = useState(0);
  const [Open, setOpen] = useState<Picker | null>(null);
  const chooser = useRef<HTMLButtonElement>(null);
  const known = file && file.id === value ? file : undefined;

  useEffect(() => {
    fail('');
    if (!value || known) return;
    const request = new AbortController();
    setFile(undefined);
    getMedia(value, request.signal).then(setFile, (cause) => {
      if (!request.signal.aborted) fail(messageOf(cause));
    });
    return () => request.abort();
  }, [value, attempt]);

  const open = () => {
    fail('');
    loadMediaPicker().then((m) => setOpen(() => m.MediaPicker), () => fail('The library could not be opened. Try again.'));
  };
  return (
    <div class="file-field" role="group" aria-labelledby={`${id}-label`} aria-describedby={error ? `${id}-error` : undefined}>
      <span class="file-field__label" id={`${id}-label`}>{label}{required && <span aria-hidden="true"> *</span>}</span>
      <div class={error ? 'file-field__box is-invalid' : 'file-field__box'}>
        {known ? (
          <>
            <span class="file-field__thumb"><Thumb item={known} /></span>
            <span class="file-field__name">
              <a href={known.src} target="_blank" rel="noopener noreferrer">{known.name}</a>
              <small>{formatName(known.mime)} · {known.durationMs === null ? '' : `${lengthOf(known.durationMs)} · `}{sizeOf(known.bytes)}</small>
            </span>
          </>
        ) : value ? (
          <span class="file-field__name" role={failed ? undefined : 'status'}>
            {failed ? '' : file === null ? 'This file is no longer in the library.' : 'Loading…'}
          </span>
        ) : (
          <span class="file-field__name">{kind === 'image' ? 'No image chosen' : 'No file chosen'}</span>
        )}
        <span class="file-field__actions">
          <button ref={chooser} class="g-button g-button--secondary" type="button" disabled={disabled} aria-label={`${value ? 'Replace' : 'Choose'}: ${label}`} onClick={open}>
            {value ? 'Replace' : 'Choose'}
          </button>
          {value && (
            <button class="g-button g-button--ghost" type="button" disabled={disabled} aria-label={`Remove: ${label}`} onClick={() => {
              onChange(null);
              chooser.current?.focus();
            }}>Remove</button>
          )}
        </span>
      </div>
      {failed && (
        <p role="alert">{failed} {value && !known && <button class="g-button g-button--ghost" type="button" onClick={() => retry(attempt + 1)}>Try again</button>}</p>
      )}
      {error && <span role="alert" class="field-error" id={`${id}-error`}>{error}</span>}
      {Open && (
        <Open
          kind={kind}
          onChoose={(chosen) => {
            setOpen(null);
            setFile(chosen);
            onChange(chosen.id, chosen);
          }}
          onClose={() => setOpen(null)}
        />
      )}
    </div>
  );
}
