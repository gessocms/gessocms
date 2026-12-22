import { useEffect, useState } from 'preact/hooks';
import type { RichTextFieldProps } from './RichTextField';

type Entry = typeof import('./entry');

/** The writing editor, fetched the first time a rich text field is shown. */
export function RichTextField(props: RichTextFieldProps) {
  const [Field, setField] = useState<Entry['RichTextField'] | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let live = true;
    setFailed(false);
    // A browser remembers a failed import, so another try needs another address.
    const url = `./richtext.js${attempt ? `?${attempt}` : ''}`;
    (import.meta.env.DEV ? import('./entry') : import(/* @vite-ignore */ url)).then(
      (m: Entry) => live && setField(() => m.RichTextField),
      () => live && setFailed(true),
    );
    return () => {
      live = false;
    };
  }, [attempt]);
  if (Field) return <Field {...props} />;
  return (
    <div class="field">
      <span>{props.label}</span>
      {failed ? (
        <span role="alert">
          The editor could not be loaded.{' '}
          <button type="button" class="content-link" onClick={() => retry(attempt + 1)}>Try again</button>
        </span>
      ) : (
        <span role="status">Opening the editor…</span>
      )}
    </div>
  );
}
