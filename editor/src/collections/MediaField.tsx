import { useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { uploadMedia, type MediaItem } from '../media/api';
import { formatName, kindOfFile, lengthOf, sizeOf } from '../media/formats';
import { loadMediaPicker } from '../media/load';
import { Thumb } from '../media/Thumb';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { Icon, LEFT, RIGHT, CROSS } from './Icon';

type Picker = typeof import('../media/MediaPicker').MediaPicker;

export interface MediaFieldProps {
  id: string;
  name: string;
  /** Ids of the files. */
  value: string[];
  onChange: (ids: string[]) => void;
  /** Several in order, and not one. */
  several?: boolean;
  /** Takes a document, a video or a recording as well. */
  anyKind?: boolean;
  files: ReadonlyMap<string, MediaItem>;
  learn: (item: MediaItem) => void;
  disabled?: boolean;
  describedBy?: string;
}

/** Pictures or a file from the media library. New ones can be dropped here. */
export function MediaField({ id, name, value, onChange, several, anyKind, files, learn, disabled, describedBy }: MediaFieldProps) {
  const [Library, open] = useState<Picker>();
  const [error, fail] = useState('');
  const [sending, send] = useState(0);
  const [over, drag] = useState(false);
  // Uploads take a while. What was chosen meanwhile stays.
  const latest = useRef(value);
  latest.current = value;
  const add = (item: MediaItem) => {
    learn(item);
    const rest = several ? latest.current.filter((other) => other !== item.id) : [];
    latest.current = [...rest, item.id];
    onChange(latest.current);
  };
  async function upload(list: FileList | null | undefined) {
    const taken = (file: File) => (anyKind ? kindOfFile(file) !== null : kindOfFile(file) === 'image');
    const images = [...(list ?? [])].filter(taken).slice(0, several ? undefined : 1);
    if (!images.length) return fail(anyKind ? 'The library does not take files of this type.' : 'Only images can be added here.');
    fail('');
    send((n) => n + images.length);
    for (const file of images) {
      try {
        add(await uploadMedia(file, ''));
      } catch (cause) {
        fail(`${file.name} was not uploaded. ${messageOf(cause)}`);
      }
      send((n) => n - 1);
    }
  }
  const pick = () =>
    void loadMediaPicker().then(
      (mod) => open(() => mod.MediaPicker),
      () => fail('Couldn’t open the media library. Try again.'),
    );
  function move(at: number, by: number) {
    const next = [...value];
    next.splice(at + by, 0, ...next.splice(at, 1));
    onChange(next);
  }
  const receives = !disabled && can('edit');
  const [one, a] = anyKind ? ['file', 'a file'] : ['image', 'an image'];
  const action = several ? (value.length ? 'Add or remove images' : 'Choose images') : value.length ? `Change ${one}` : `Choose ${a}`;
  return (
    <div
      class={`media-field${over ? ' is-over' : ''}${several ? ' is-gallery' : ''}`}
      onDragOver={(event) => {
        if (!receives || !event.dataTransfer?.types.includes('Files')) return;
        event.preventDefault();
        drag(true);
      }}
      onDragLeave={() => drag(false)}
      onDrop={(event) => {
        drag(false);
        if (!receives || !event.dataTransfer?.files.length) return;
        event.preventDefault();
        void upload(event.dataTransfer.files);
      }}
    >
      {value.length > 0 && (
        <ul>
          {value.map((file, i) => {
            const item = files.get(file);
            const called = item?.name ?? 'Missing file';
            return (
              <li key={file}>
                {item ? <span class="media-thumb"><Thumb item={item} /></span> : <span class="is-missing">{called}</span>}
                <small title={called}>
                  {item && anyKind ? <a href={item.src} target="_blank" rel="noopener noreferrer">{called}</a> : called}
                  {item && item.kind !== 'image' && ` · ${formatName(item.mime)} · ${item.durationMs === null ? '' : `${lengthOf(item.durationMs)} · `}${sizeOf(item.bytes)}`}
                  {item?.kind === 'image' && !item.alt && <em> · no alt text</em>}
                </small>
                {!disabled && (
                  <span class="media-tools">
                    {several && value.length > 1 && (
                      <>
                        <Button variant="ghost" aria-label={`Move ${called} forward`} disabled={!i} onClick={() => move(i, -1)}><Icon path={LEFT} /></Button>
                        <Button variant="ghost" aria-label={`Move ${called} back`} disabled={i === value.length - 1} onClick={() => move(i, 1)}><Icon path={RIGHT} /></Button>
                      </>
                    )}
                    <Button variant="ghost" aria-label={`Remove ${called}`} onClick={() => onChange(value.filter((other) => other !== file))}><Icon path={CROSS} /></Button>
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {!disabled && (
        <Button id={id} aria-label={`${action} for ${name}`} aria-describedby={describedBy} onClick={pick}>{action}</Button>
      )}
      {receives && !value.length && <small class="media-hint">or drop {several ? 'files' : 'a file'} here</small>}
      {disabled && !value.length && <p class="muted">None</p>}
      {sending > 0 && <p role="status">Uploading {sending === 1 ? a : `${sending} images`}…</p>}
      {error && <p class="field-error" role="alert">{error}</p>}
      {Library && (
        <Library
          chosen={several ? value : undefined}
          onClose={() => open(undefined)}
          kind={anyKind ? undefined : 'image'}
          onChoose={(item) => {
            if (several && value.includes(item.id)) return onChange(value.filter((other) => other !== item.id));
            add(item);
            if (!several) open(undefined);
          }}
        />
      )}
    </div>
  );
}
