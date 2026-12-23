import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { BLOCKS } from '../canvas/rich';
import { uploadMedia, toPicked, type PickedImage } from '../media/api';
import { LinkPicker } from './LinkPicker';
import { RichText, type RichTextProps } from './RichText';

type Picker = typeof import('../media/MediaPicker')['MediaPicker'];
type Ask<T> = (answer: T | null) => void;

export type RichTextFieldProps = Pick<RichTextProps, 'label' | 'value' | 'onChange' | 'onUploading' | 'placeholder' | 'required' | 'mode' | 'onDone' | 'typed'> & {
  disabled?: boolean;
  error?: string | null;
  /**
   * Take and give a text of one paragraph without its tag. A text block on a page is that
   * paragraph already, and can be edited in place as long as it has no other blocks.
   */
  bare?: boolean;
};

export const wrap = (html: string) => (html && !BLOCKS.test(html) ? `<p>${html}</p>` : html);
export function unwrap(html: string): string {
  const line = /^<p>([^]*)<\/p>$/.exec(html)?.[1];
  return line === undefined || BLOCKS.test(line) ? html : line;
}

/** The writing editor, connected to this site's media library and pages. */
export function RichTextField({ disabled = false, error, label, bare, ...props }: RichTextFieldProps) {
  const id = useId();
  const [Library, setLibrary] = useState<Picker | null>(null);
  const [asking, setAsking] = useState<'media' | 'link' | null>(null);
  const answer = useRef<Ask<never> | null>(null);
  const finish = (value: unknown) => {
    const reply = answer.current as Ask<unknown> | null;
    answer.current = null;
    setAsking(null);
    reply?.(value);
  };
  // Whoever waits for an answer gets one, also when the field goes away.
  useEffect(() => () => answer.current?.(null), []);

  const ask = <T,>(what: 'media' | 'link') =>
    new Promise<T | null>((resolve) => {
      answer.current?.(null);
      answer.current = resolve as Ask<never>;
      setAsking(what);
    });
  const pickMedia = async () => {
    if (!Library) {
      const url = './media.js';
      const mod: typeof import('../media/MediaPicker') = await (import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url));
      setLibrary(() => mod.MediaPicker);
    }
    return ask<PickedImage>('media');
  };

  return (
    <div class="rt-field">
      <span class="rt-label">{label}{props.required && <span aria-hidden="true"> *</span>}</span>
      <RichText {...props} value={bare ? wrap(props.value) : props.value}
        onChange={bare ? (html) => props.onChange(unwrap(html)) : props.onChange}
        label={label} readOnly={disabled} invalid={!!error} describedBy={error ? `${id}-error` : undefined}
        onUploadImage={async (file) => toPicked(await uploadMedia(file, ''))}
        pickMedia={pickMedia} pickLink={() => ask<{ href: string; label: string }>('link')} />
      {error && <span role="alert" id={`${id}-error`}>{error}</span>}
      {asking === 'media' && Library && <Library onPick={finish} onClose={() => finish(null)} />}
      {asking === 'link' && <LinkPicker onPick={finish} onClose={() => finish(null)} />}
    </div>
  );
}
