import { useEffect, useRef, useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { describeMedia, listMedia, thumbnail, uploadMedia, type MediaChange, type MediaItem } from './api';
import { formatName, lengthOf, sizeOf } from './formats';

type Usage = {
  pages: { id: string; title: string; draft: boolean; published: boolean }[];
  /** Uses outside the pages, such as an item or the site header. */
  places: { kind: string; id: string; name: string; draft: boolean; published: boolean; trashed: boolean }[];
  /** Pages and items with a saved version that shows the file. */
  versions: number;
  more: boolean;
};

const shownIn = (use: { draft: boolean; published: boolean }) =>
  use.published ? (use.draft ? 'Draft and published' : 'Published only') : 'Draft only';

function PageUsage({ id, replace }: { id: string; replace?: () => void }) {
  const [result, setResult] = useState<Usage>();
  const [failed, fail] = useState(false);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const request = new AbortController();
    fail(false);
    fetch('/api/editor/media/' + encodeURIComponent(id) + '/usage', { signal: request.signal })
      .then((response) => {
        if (!response.ok) throw Error();
        return response.json();
      })
      .then((data) => {
        if (!Array.isArray(data.pages) || !Array.isArray(data.places)) throw Error();
        if (!request.signal.aborted) setResult(data);
      })
      .catch(() => {
        if (!request.signal.aborted) fail(true);
      });
    return () => request.abort();
  }, [id, attempt]);

  const inDrafts =
    !!result && [...result.pages, ...result.places.filter((place) => place.kind === 'item')].some((use) => use.draft);
  return (
    <section class="asset-usage" aria-label="Where it is used">
      <h4>Used in</h4>
      {failed ? (
        <p role="alert">
          Couldn’t check where it is used.{' '}
          <button type="button" onClick={() => retry(attempt + 1)}>
            Retry
          </button>
        </p>
      ) : !result ? (
        <p role="status">Checking…</p>
      ) : result.pages.length + result.places.length === 0 ? (
        <p>Not used anywhere.</p>
      ) : (
        <ul>
          {result.pages.map((page) => (
            <li key={page.id}>
              <a href={'?page=' + encodeURIComponent(page.id)} target="_blank" rel="noopener noreferrer">
                {page.title || 'Untitled page'} <span aria-hidden="true">↗</span>
              </a>
              <small>{shownIn(page)}</small>
            </li>
          ))}
          {result.places.map((place) => {
            const name = place.name.charAt(0).toUpperCase() + place.name.slice(1);
            const item = place.kind === 'item';
            const captions = place.kind === 'captions';
            return (
              <li key={place.kind + place.id + place.name}>
                {item && !place.trashed ? (
                  <a href={'?item=' + encodeURIComponent(place.id)} target="_blank" rel="noopener noreferrer">
                    {name} <span aria-hidden="true">↗</span>
                  </a>
                ) : (
                  name
                )}
                {!captions && <small>{item ? shownIn(place) : place.published ? 'On the live site' : 'Not on the live site'}</small>}
              </li>
            );
          })}
        </ul>
      )}
      {result?.more && <p>Showing the first 50 of each kind.</p>}
      {!!result?.versions && (
        <p>
          Also in saved versions of {result.versions} {result.versions === 1 ? 'page or item' : 'pages or items'}.
          Restoring one of them needs this file.
        </p>
      )}
      {replace && result && (result.more || inDrafts) && (
        <button class="asset-action" type="button" onClick={replace}>Replace in drafts</button>
      )}
    </section>
  );
}

/** The file itself, as far as a browser can show it. */
function Preview({ item }: { item: MediaItem }) {
  const [broken, breaks] = useState(false);
  if (broken) return <p class="asset-empty" role="status">This browser cannot play the file. Download it to use it.</p>;
  switch (item.kind) {
    case 'image':
      return <img class="asset-preview" src={thumbnail(item)} alt={item.alt} />;
    case 'video':
      return (
        <video class="asset-preview" key={JSON.stringify(item.captions)} src={item.src} controls preload="metadata" playsInline aria-label={item.name} onError={() => breaks(true)}>
          {item.captions.map((caption) => (
            <track key={caption.language} kind="captions" src={caption.src} srcLang={caption.language} label={caption.label} default={caption.default} />
          ))}
        </video>
      );
    case 'audio':
      return <audio class="asset-audio" src={item.src} controls preload="metadata" aria-label={item.name} onError={() => breaks(true)} />;
    default:
      return item.mime === 'application/pdf'
        ? <iframe class="asset-pdf" src={item.src} title={`Pages of ${item.name}`} loading="lazy" />
        : null;
  }
}

/** Asks, for each form, whether typed input may go. */
export type Leave = { current: (() => boolean)[] };
type FormProps = { item: MediaItem; saved: (item: MediaItem) => void; leave: Leave };

/** The name of a file and, for an image, the words for people who do not see it. */
function Words({ item, saved, leave }: FormProps) {
  const [name, rename] = useState(item.name);
  const [alt, describe] = useState(item.alt);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const image = item.kind === 'image';
  const change: MediaChange = {
    ...(name.trim() !== item.name && { name: name.trim() }),
    ...(alt.trim() !== item.alt && { alt: alt.trim() }),
  };
  const changed = Object.keys(change).length > 0;
  leave.current[0] = useUnsaved(changed).mayClose;
  async function save(event: Event) {
    event.preventDefault();
    if (busy || !changed) return;
    wait(true);
    errors.clear();
    try {
      const done = await withApproval('edit', null, (extra) => describeMedia(item.id, change, extra));
      if (done) {
        rename(done.value.name);
        describe(done.value.alt);
        saved(done.value);
      }
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait(false);
    }
  }
  return (
    <form class="asset-form" onSubmit={save}>
      <label>
        Name<span class="sr-only"> of {item.name}</span>
        <input type="text" maxLength={255} required value={name} disabled={busy} onInput={(event) => rename(event.currentTarget.value)} {...errors.at('name')} />
      </label>
      {errors.note('name')}
      {image && (
        <>
          <label>
            Alt text<span class="sr-only"> of {item.name}</span>
            <textarea
              rows={3}
              maxLength={300}
              value={alt}
              disabled={busy}
              placeholder="Say what the image shows"
              onInput={(event) => describe(event.currentTarget.value)}
              {...errors.at('alt', 'asset-alt-hint')}
            />
          </label>
          {errors.note('alt')}
          <small id="asset-alt-hint">Pages that gave this image a text of their own keep it.</small>
        </>
      )}
      {errors.rest()}
      <button class="asset-action" type="submit" disabled={busy || !changed}>
        {busy ? 'Saving…' : image ? 'Save name and alt text' : 'Save name'}
      </button>
    </form>
  );
}

type Line = { mediaId: string; language: string; label: string; default: boolean };

/** The name of a language in that language, or nothing for a tag nobody knows. */
export function languageName(tag: string): string {
  try {
    const name = new Intl.DisplayNames([tag], { type: 'language', fallback: 'none' }).of(tag) ?? '';
    return name.charAt(0).toLocaleUpperCase(tag) + name.slice(1);
  } catch {
    return '';
  }
}

/** `en` for "talk.en.vtt", so that nobody has to type it. */
export const languageOf = (file: string) => /[._-]([a-z]{2,3}(?:-[A-Z]{2})?)\.vtt$/.exec(file)?.[1] ?? '';

/** The texts under a video, one file for each language. */
function Captions({ item, saved, leave }: FormProps) {
  const before: Line[] = item.captions.map(({ mediaId, language, label, default: first }) => ({ mediaId, language, label, default: first }));
  const [lines, setLines] = useState(before);
  const [library, setLibrary] = useState<MediaItem[]>([]);
  const [busy, wait] = useState('');
  const errors = useFieldErrors();
  const file = useRef<HTMLInputElement>(null);
  const changed = differs(lines, before);
  leave.current[1] = useUnsaved(changed).mayClose;
  useEffect(() => {
    const request = new AbortController();
    listMedia({ mime: 'text/vtt', signal: request.signal }).then((page) => setLibrary(page.items), () => {});
    return () => request.abort();
  }, []);
  const edit = (index: number, part: Partial<Line>) => setLines(lines.map((line, i) => (i === index ? { ...line, ...part } : line)));
  const add = (captions: MediaItem) => {
    const language = languageOf(captions.name);
    setLibrary((all) => [captions, ...all.filter((other) => other.id !== captions.id)]);
    setLines((all) => [...all, { mediaId: captions.id, language, label: languageName(language), default: !all.length }]);
  };
  const attempt = async (what: string, step: () => Promise<void>) => {
    wait(what);
    errors.clear();
    try {
      await step();
    } catch (cause) {
      errors.fail(cause);
    } finally {
      wait('');
    }
  };
  const upload = () => attempt('Uploading…', async () => {
    const chosen = file.current?.files?.[0];
    if (!chosen) return;
    try {
      const done = await uploadMedia(chosen, '');
      if (done.mime !== 'text/vtt') throw new Error('Captions have to be a WebVTT file, which ends in .vtt.');
      add(done);
    } finally {
      if (file.current) file.current.value = '';
    }
  });
  const save = (event: Event) => {
    event.preventDefault();
    void attempt('Saving…', async () => {
      const captions = lines.map((line) => ({ ...line, language: line.language.trim(), label: line.label.trim() }));
      const done = await withApproval('edit', null, (extra) => describeMedia(item.id, { captions }, extra));
      if (!done) return;
      setLines(done.value.captions.map(({ mediaId, language, label, default: first }) => ({ mediaId, language, label, default: first })));
      saved(done.value);
    });
  };
  const unused = library.filter((other) => !lines.some((line) => line.mediaId === other.id));
  const nameOf = (id: string) => library.find((other) => other.id === id)?.name ?? 'Captions';
  return (
    <form class="asset-form" aria-label="Captions" onSubmit={save}>
      <h4>Captions</h4>
      {!lines.length && <small>Captions let people follow the video without sound. Add a WebVTT file for each language.</small>}
      {lines.map((line, index) => (
        <fieldset key={line.mediaId} class="caption-line" disabled={!!busy}>
          <legend>{nameOf(line.mediaId)}</legend>
          <label>
            Language
            <input type="text" required maxLength={35} placeholder="en, pt-BR" autocapitalize="off" spellcheck={false} value={line.language}
              onInput={(event) => {
                const language = event.currentTarget.value;
                const follows = !line.label || line.label === languageName(line.language);
                edit(index, { language, ...(follows && { label: languageName(language.trim()) }) });
              }} />
          </label>
          <label>
            Name in the player
            <input type="text" maxLength={60} value={line.label} onInput={(event) => edit(index, { label: event.currentTarget.value })} />
          </label>
          <label class="caption-first">
            <input type="checkbox" checked={line.default}
              onChange={(event) => setLines(lines.map((other, i) => ({ ...other, default: i === index && event.currentTarget.checked })))} />
            Shown from the start
          </label>
          <button class="asset-action" type="button" aria-label={`Remove the captions ${nameOf(line.mediaId)}`} onClick={() => setLines(lines.filter((_, i) => i !== index))}>Remove</button>
        </fieldset>
      ))}
      <input ref={file} class="sr-only" type="file" tabIndex={-1} aria-label="Captions file" accept="text/vtt,.vtt" onChange={() => void upload()} />
      <div class="asset-actions">
        <button class="asset-action" type="button" disabled={!!busy} onClick={() => file.current?.click()}>Upload captions</button>
        {unused.length > 0 && (
          <select aria-label="Captions from the library" value="" disabled={!!busy} onChange={(event) => {
            const chosen = unused.find((other) => other.id === event.currentTarget.value);
            event.currentTarget.value = '';
            if (chosen) add(chosen);
          }}>
            <option value="">From the library…</option>
            {unused.map((other) => <option key={other.id} value={other.id}>{other.name}</option>)}
          </select>
        )}
      </div>
      {errors.note('captions')}
      {errors.rest()}
      {(changed || busy) && <button class="asset-action asset-confirm" type="submit" disabled={!!busy} {...errors.at('captions')}>{busy || 'Save captions'}</button>}
    </form>
  );
}

/** Everything about one file. Loaded on demand as `assets/mediaDetails.js`. */
export function MediaDetails({ item, saved, leave, close, replace, revision, onDelete, deleting, warning }: {
  item: MediaItem;
  /** For people who may edit. */
  saved?: (item: MediaItem) => void;
  leave: Leave;
  close: () => void;
  replace?: () => void;
  revision: number;
  onDelete?: (force: boolean) => void;
  deleting?: boolean;
  warning?: string;
}) {
  const heading = useRef<HTMLHeadingElement>(null);
  const [copied, copy] = useState('');
  useEffect(() => {
    copy('');
    heading.current?.focus();
  }, [item.id]);
  const facts = [
    formatName(item.mime),
    item.width > 0 && `${item.width} × ${item.height} px`,
    item.durationMs !== null && lengthOf(item.durationMs),
    sizeOf(item.bytes),
  ].filter(Boolean);
  return (
    <section class="asset-details" aria-label="File details">
      <header>
        <h3 ref={heading} tabIndex={-1}>
          {item.name}
        </h3>
        <button type="button" class="icon-btn" aria-label="Close details" onClick={close}>
          ×
        </button>
      </header>
      <Preview key={item.id} item={item} />
      <dl>
        <dt>File</dt>
        <dd>{facts.join(' · ')}</dd>
        {!saved && item.kind === 'image' && <>
          <dt>Alt text</dt>
          <dd>{item.alt || 'No alt text'}</dd>
        </>}
        {item.kind === 'image' && <>
          <dt>Responsive sizes</dt>
          <dd>
            {item.variants.length
              ? item.variants.map((variant) => variant.width).join(', ') + ' px'
              : 'Full size only'}
          </dd>
        </>}
      </dl>
      {saved && <Words key={item.id} item={item} saved={saved} leave={leave} />}
      {saved && item.kind === 'video' && <Captions key={item.id} item={item} saved={saved} leave={leave} />}
      <p class="asset-links">
        <a href={item.src} download={item.name}>Download</a>
        <button type="button" onClick={() => navigator.clipboard.writeText(item.src).then(() => copy('Copied.'), () => copy(item.src))}>Copy the address</button>
        <span role="status">{copied}</span>
      </p>
      {onDelete && (
        <div class="asset-actions">
          {warning && (
            <p role="alert">
              {warning}{' '}
              <button
                class="asset-action"
                type="button"
                disabled={deleting}
                onClick={() => onDelete(true)}
              >
                Delete anyway
              </button>
            </p>
          )}
          <button
            class="asset-action"
            type="button"
            disabled={deleting}
            aria-label={`Delete ${item.name}`}
            onClick={() => onDelete(false)}
          >
            {deleting ? 'Deleting…' : 'Delete'}
          </button>
        </div>
      )}
      <PageUsage key={item.id + '-' + revision} id={item.id} replace={replace} />
    </section>
  );
}
