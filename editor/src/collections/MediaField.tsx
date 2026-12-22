import { useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { thumbnail, uploadMedia, type MediaItem } from '../media/api';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { Icon, LEFT, RIGHT, CROSS } from './Icon';

type Picker = typeof import('../media/MediaPicker').MediaPicker;
const loadPicker = (): Promise<{ MediaPicker: Picker }> => {
  const url = './media.js';
  return import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url);
};

export interface MediaFieldProps {
  id: string;
  name: string;
  /** Ids of the files. */
  value: string[];
  onChange: (ids: string[]) => void;
  /** Several in order, and not one. */
  several?: boolean;
  files: ReadonlyMap<string, MediaItem>;
  learn: (item: MediaItem) => void;
  disabled?: boolean;
  describedBy?: string;
}

/** Pictures from the media library. New ones can be dropped here. */
export function MediaField({ id, name, value, onChange, several, files, learn, disabled, describedBy }: MediaFieldProps) {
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
    const images = [...(list ?? [])].filter((file) => file.type.startsWith('image/')).slice(0, several ? undefined : 1);
    if (!images.length) return fail('Only images can be added here.');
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
    void loadPicker().then(
      (mod) => open(() => mod.MediaPicker),
      () => fail('Couldn’t open the media library. Try again.'),
    );
  function move(at: number, by: number) {
    const next = [...value];
    next.splice(at + by, 0, ...next.splice(at, 1));
    onChange(next);
  }
  const receives = !disabled && can('edit');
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
                {item ? <img src={thumbnail(item)} alt={item.alt} width={item.width} height={item.height} loading="lazy" /> : <span class="is-missing">{called}</span>}
                <small title={called}>{called}{item && !item.alt && <em> · no alt text</em>}</small>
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
        <Button id={id} aria-describedby={describedBy} onClick={pick}>
          {several ? (value.length ? 'Add or remove images' : 'Choose images') : value.length ? 'Change image' : 'Choose an image'}
          <span class="sr-only"> for {name}</span>
        </Button>
      )}
      {receives && !value.length && <small class="media-hint">or drop {several ? 'files' : 'a file'} here</small>}
      {disabled && !value.length && <p class="muted">None</p>}
      {sending > 0 && <p role="status">Uploading {sending === 1 ? 'an image' : `${sending} images`}…</p>}
      {error && <p class="field-error" role="alert">{error}</p>}
      {Library && (
        <Library
          chosen={several ? value : undefined}
          onClose={() => open(undefined)}
          onPick={(_, item) => {
            if (several && value.includes(item.id)) return onChange(value.filter((other) => other !== item.id));
            add(item);
            if (!several) open(undefined);
          }}
        />
      )}
    </div>
  );
}
