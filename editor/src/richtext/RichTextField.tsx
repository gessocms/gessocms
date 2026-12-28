import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { uploadMedia, toPicked, type MediaItem } from '../media/api';
import { writingHere } from '../api/whereabouts';
import { assist, assisted } from '../assist/offer';
import type { MediaKind } from '../media/formats';
import { unwrap, wrap } from './bare';
import { LinkPicker } from './LinkPicker';
import { RichText, type RichTextProps } from './RichText';
import type { Picture } from './uploads';

const named = (item: MediaItem): Picture => ({ ...toPicked(item), name: item.name });

type Picker = typeof import('../media/MediaPicker')['MediaPicker'];
type Ask<T> = (answer: T | null) => void;

export type RichTextFieldProps = Pick<RichTextProps, 'label' | 'value' | 'onChange' | 'onUploading' | 'placeholder' | 'required' | 'mode' | 'onDone' | 'onUndo' | 'typed' | 'writers' | 'onPlace'> & {
  disabled?: boolean;
  error?: string | null;
  /**
   * Take and give a text of one paragraph without its tag. A text block on a page is that
   * paragraph already, and can be edited in place as long as it has no other blocks.
   */
  bare?: boolean;
};

/** The writing editor, connected to this site's media library and pages. */
export function RichTextField({ disabled = false, error, label, bare, ...props }: RichTextFieldProps) {
  const id = useId();
  const [Library, setLibrary] = useState<Picker | null>(null);
  const [asking, setAsking] = useState<MediaKind | 'link' | null>(null);
  const [many, choose] = useState<MediaItem[] | null>(null);
  const [words, look] = useState('');
  const answer = useRef<Ask<never> | null>(null);
  const finish = (value: unknown) => {
    const reply = answer.current as Ask<unknown> | null;
    answer.current = null;
    setAsking(null);
    choose(null);
    reply?.(value);
  };
  // Whoever waits for an answer gets one, also when the field goes away.
  useEffect(() => () => answer.current?.(null), []);

  const ask = <T,>(what: MediaKind | 'link') =>
    new Promise<T | null>((resolve) => {
      answer.current?.(null);
      answer.current = resolve as Ask<never>;
      setAsking(what);
    });
  const pickMedia = async (kind: MediaKind) => {
    if (!Library) {
      const url = './media.js';
      const mod: typeof import('../media/MediaPicker') = await (import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url));
      setLibrary(() => mod.MediaPicker);
    }
    return ask<Picture>(kind);
  };

  return (
    <div class="rt-field">
      <span class="rt-label">{label}{props.required && <span aria-hidden="true"> *</span>}</span>
      {!!props.writers?.length && <span class="field-writers" role="status">{writingHere(props.writers.map(({ name }) => name))}</span>}
      <RichText {...props} value={bare ? wrap(props.value) : props.value}
        onChange={bare ? (html, before) => props.onChange(unwrap(html), unwrap(before)) : props.onChange}
        label={label} readOnly={disabled} invalid={!!error} describedBy={error ? `${id}-error` : undefined}
        onUpload={async (file) => named(await uploadMedia(file, ''))}
        askAi={assisted() ? (text, part) => assist({ what: 'text', text, part, about: globalThis.__gesso?.store.getState().page?.name }) : undefined}
        pickMedia={pickMedia} pickMany={() => {
          choose([]);
          return pickMedia('image') as unknown as Promise<Picture[] | null>;
        }} pickLink={(words = '') => {
          look(words);
          return ask<{ href: string; label: string }>('link');
        }} />
      {error && <span role="alert" id={`${id}-error`}>{error}</span>}
      {asking && asking !== 'link' && Library && (many
        ? <Library kind="image" chosen={many.map(({ id }) => id)} onClose={() => finish(many.map(named))}
          onChoose={(item) => choose((now) => now && (now.some(({ id }) => id === item.id) ? now.filter(({ id }) => id !== item.id) : [...now, item]))} />
        : <Library kind={asking} onChoose={(item) => finish(named(item))} onClose={() => finish(null)} />)}
      {asking === 'link' && <LinkPicker words={words} onPick={finish} onClose={() => finish(null)} />}
    </div>
  );
}
