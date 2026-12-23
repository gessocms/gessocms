import type { JSX, Ref } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { describeMedia, uploadMedia, type MediaItem } from '../media/api';
import { formatName, kindOfFile, lengthOf, sizeOf } from '../media/formats';
import { loadMediaPicker } from '../media/load';
import { Thumb } from '../media/Thumb';
import { can } from '../state/role';
import { Button, Input } from '../ui/controls';
import { moved, useSortable } from '../ui/sortable';
import { CROSS, GRIP, Icon, LEFT, RIGHT } from './Icon';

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

type Drag = Pick<JSX.IntrinsicElements['span'], 'onPointerDown' | 'onPointerMove' | 'onPointerUp' | 'onPointerCancel'>;
/** Drag with a mouse only. */
const withMouse = (drag: unknown): Drag => {
  const { onPointerDown, ...rest } = drag as Drag;
  return { ...rest, onPointerDown: (event) => event.pointerType === 'mouse' && (onPointerDown as (e: typeof event) => void)(event) };
};

/** People who cannot see a picture get this instead. It belongs to the file, wherever that is shown. */
function AltText({ item, learn, readOnly }: { item: MediaItem; learn: (item: MediaItem) => void; readOnly: boolean }) {
  const [text, type] = useState<string>();
  const [error, fail] = useState('');
  const input = useRef<HTMLInputElement>(null);
  const open = text !== undefined;
  useLayoutEffect(() => input.current?.focus(), [open]);
  if (readOnly) return <em class="media-alt">No alt text</em>;
  if (!open) return <Button variant="ghost" class="media-alt" aria-label={`Describe ${item.name}`} onClick={() => type('')}>Add alt text</Button>;
  async function save() {
    if (!text?.trim()) return type(undefined);
    fail('');
    try {
      learn(await describeMedia(item.id, { alt: text.trim() }));
    } catch (cause) {
      fail(messageOf(cause));
    }
  }
  return (
    <span class="media-alt">
      <Input ref={input} aria-label={`Alt text of ${item.name}`} placeholder="What it shows" maxLength={300} value={text} onInput={(e) => type(e.currentTarget.value)}
        onBlur={() => void save()}
        onKeyDown={(e) => {
          if (e.key === 'Escape') type(undefined);
          if (e.key !== 'Enter' || e.isComposing) return;
          e.preventDefault();
          e.currentTarget.blur();
        }} />
      {error && <span class="field-error" role="alert">{error}</span>}
    </span>
  );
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
  const [said, say] = useState('');
  const [, draw] = useState(0);
  const move = (from: number, to: number) => {
    onChange(moved(value, from, to));
    say(`${files.get(value[from])?.name ?? 'File'} is now ${to + 1} of ${value.length}.`);
  };
  const { list, handle, row, dragging } = useSortable(value.length, move, true);
  const sorts = several && !disabled && value.length > 1;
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
        <ul ref={list as Ref<HTMLUListElement>}>
          {value.map((file, i) => {
            const item = files.get(file);
            const called = item?.name ?? 'Missing file';
            return (
              <li key={file} class={row(i)}>
                {/* A finger on the picture scrolls. The handle moves it for everybody. */}
                {item ? (
                  <span class="media-thumb" {...(sorts ? withMouse(dragging(i)) : {})} data-sorts={sorts || undefined}><Thumb item={item} /></span>
                ) : <span class="is-missing">{called}</span>}
                {sorts && (
                  <span class="media-steps">
                    <button type="button" aria-label={`Move ${called} forward`} disabled={!i} onClick={() => move(i, i - 1)}><Icon path={LEFT} size={14} /></button>
                    <small title={called}>{called}</small>
                    <button type="button" aria-label={`Move ${called} back`} disabled={i === value.length - 1} onClick={() => move(i, i + 1)}><Icon path={RIGHT} size={14} /></button>
                  </span>
                )}
                {!sorts && <small title={called}>
                  {item && anyKind ? <a href={item.src} target="_blank" rel="noopener noreferrer">{called}</a> : called}
                  {item && item.kind !== 'image' && ` · ${formatName(item.mime)} · ${item.durationMs === null ? '' : `${lengthOf(item.durationMs)} · `}${sizeOf(item.bytes)}`}
                </small>}
                {item?.kind === 'image' && !item.alt && (
                  <AltText item={item} readOnly={!receives} learn={(next) => {
                    learn(next);
                    draw((n) => n + 1);
                  }} />
                )}
                {!disabled && (
                  <span class="media-tools">
                    {sorts && <button {...handle(i, called)}><Icon path={GRIP} /></button>}
                    <Button variant="ghost" aria-label={`Remove ${called}`} onClick={() => onChange(value.filter((other) => other !== file))}><Icon path={CROSS} /></Button>
                  </span>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {sorts && <span class="sr-only" role="status">{said}</span>}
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
