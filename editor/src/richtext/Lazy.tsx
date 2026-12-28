import { useEffect, useRef, useState } from 'preact/hooks';
import type { RichTextFieldProps } from './RichTextField';
import { t } from '../words';

type Entry = typeof import('./entry');

const escaped = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const paragraphs = (text: string) => text.split('\n').map((line) => `<p>${escaped(line)}</p>`).join('');

/**
 * The writing editor, fetched the first time a rich text field is shown. Whoever
 * is faster than the connection writes in a plain box, and what they typed is
 * typed again in the editor.
 */
export function RichTextField(props: RichTextFieldProps) {
  const [Field, setField] = useState<Entry['RichTextField'] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, retry] = useState(0);
  const plain = useRef(!props.value && !props.bare && !props.disabled);
  const place = useRef<HTMLDivElement>(null);
  const early = useRef<{ typed?: string; value?: string }>({});
  useEffect(() => {
    let live = true;
    setFailed(false);
    // A browser remembers a failed import, so another try needs another address.
    const url = `./richtext.js${attempt ? `?${attempt}` : ''}`;
    (import.meta.env.DEV ? import('./entry') : import(/* @vite-ignore */ url)).then(
      (m: Entry) => {
        if (!live) return;
        const box = place.current?.querySelector('textarea');
        // The box starts empty, and what it holds has been passed on as plain paragraphs.
        if (box?.value) early.current = { typed: box.value, value: '' };
        else if (place.current?.contains(document.activeElement)) early.current = { typed: '' };
        setField(() => m.RichTextField);
      },
      () => {
        if (!live) return;
        plain.current = false;
        setFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, [attempt]);
  if (Field) {
    const { typed, value } = early.current;
    early.current = {};
    return <Field {...props} value={value ?? props.value} typed={typed} />;
  }
  return (
    <div class="field" ref={place}>
      <span>{props.label}</span>
      {failed ? (
        <span role="alert">
          {t('richtext.Lazy.the_editor_could_not_be')}{' '}
          <button type="button" class="content-link" onClick={() => retry(attempt + 1)}>{t('richtext.Lazy.try_again')}</button>
        </span>
      ) : (
        <>
          {plain.current && <textarea class="g-input rt-early" aria-label={props.label} rows={8} placeholder={props.placeholder}
            onInput={(e) => props.onChange(e.currentTarget.value && paragraphs(e.currentTarget.value), props.value)} />}
          <span role="status" class="rt-opening" tabIndex={-1}>{t('richtext.Lazy.opening_the_editor')}</span>
        </>
      )}
    </div>
  );
}
