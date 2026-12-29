import { useEffect, useRef, useState } from 'preact/hooks';
import { AskAi } from '../assist/offer';
import { withApproval } from '../pages/approvals';
import { asked as toAsk } from './asked';
import { Close } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { describeMedia, listMedia, thumbnail, uploadMedia, type MediaChange, type MediaItem } from './api';
import { formatName, lengthOf, sizeOf } from './formats';
import { LoadError } from '../ui/loaded';
import { t } from '../words';

type Usage = {
  pages: { id: string; title: string; draft: boolean; published: boolean }[];
  /** Uses outside the pages, such as an item or the site header. */
  places: { kind: string; id: string; name: string; draft: boolean; published: boolean; trashed: boolean }[];
  /** Pages and items with a saved version that shows the file. */
  versions: number;
  more: boolean;
};

const shownIn = (use: { draft: boolean; published: boolean }) =>
  use.published ? (use.draft ? t('media.MediaDetails.draft_and_published') : t('media.MediaDetails.published_only')) : t('media.MediaDetails.draft_only');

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
    <section class="asset-usage" aria-label={t('media.MediaDetails.where_it_is_used')}>
      <h4>{t('media.MediaDetails.used_in')}</h4>
      {failed ? (
        <LoadError retry={() => retry(attempt + 1)}>{t('media.MediaDetails.couldnt_check_where_it_is')}</LoadError>
      ) : !result ? (
        <p role="status">{t('media.MediaDetails.checking')}</p>
      ) : result.pages.length + result.places.length === 0 ? (
        <p>{t('media.MediaDetails.not_used_anywhere')}</p>
      ) : (
        <ul>
          {result.pages.map((page) => (
            <li key={page.id}>
              <a href={'?page=' + encodeURIComponent(page.id)} target="_blank" rel="noopener noreferrer">
                {page.title || t('media.MediaDetails.untitled_page')} <span aria-hidden="true">↗</span>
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
                {!captions && <small>{item ? shownIn(place) : place.published ? t('media.MediaDetails.on_the_live_site') : t('media.MediaDetails.not_on_the_live_site')}</small>}
              </li>
            );
          })}
        </ul>
      )}
      {result?.more && <p>{t('media.MediaDetails.showing_the_first_50_of')}</p>}
      {!!result?.versions && (
        <p>
          {t('media.MediaDetails.also_in_saved_versions_of', { versions: result.versions, value: result.versions === 1 ? t('media.MediaDetails.page_or_item') : t('media.MediaDetails.pages_or_items') })}
        </p>
      )}
      {replace && result && (result.more || inDrafts) && (
        <button class="asset-action" type="button" onClick={replace}>{t('media.MediaDetails.replace_in_drafts')}</button>
      )}
    </section>
  );
}

/** The file itself, as far as a browser can show it. */
function Preview({ item }: { item: MediaItem }) {
  const [broken, breaks] = useState(false);
  if (broken) return <p class="asset-empty" role="status">{t('media.MediaDetails.this_browser_cannot_play_the')}</p>;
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
        ? <iframe class="asset-pdf" src={item.src} title={t('media.MediaDetails.pages_of', { name: item.name })} loading="lazy" />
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
      const done = await withApproval('edit', await toAsk('media.describe', item.id, change, () => { rename(item.name); describe(item.alt); }), (extra) => describeMedia(item.id, change, extra));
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
        {t('media.MediaDetails.name')}<span class="sr-only"> {t('media.MediaDetails.of', { name: item.name })}</span>
        <input type="text" maxLength={255} required value={name} disabled={busy} onInput={(event) => rename(event.currentTarget.value)} {...errors.at('name')} />
      </label>
      {errors.note('name')}
      {image && (
        <>
          <label>
            {t('media.MediaDetails.alt_text')}<span class="sr-only"> {t('media.MediaDetails.of', { name: item.name })}</span>
            <textarea
              rows={3}
              maxLength={300}
              value={alt}
              disabled={busy}
              placeholder={t('media.MediaDetails.say_what_the_image_shows')}
              onInput={(event) => describe(event.currentTarget.value)}
              {...errors.at('alt', 'asset-alt-hint')}
            />
          </label>
          {errors.note('alt')}
          <AskAi class="asset-action" disabled={busy} want={() => ({ what: 'picture', media: item.id })} done={describe}>{t('assist.offer.describe')}</AskAi>
          <small id="asset-alt-hint">{t('media.MediaDetails.pages_that_gave_this_image')}</small>
        </>
      )}
      {errors.rest()}
      <button class="asset-action" type="submit" disabled={busy || !changed}>
        {busy ? t('media.MediaDetails.saving') : image ? t('media.MediaDetails.save_name_and_alt_text') : t('media.MediaDetails.save_name')}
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
  const upload = () => attempt(t('media.MediaDetails.uploading'), async () => {
    const chosen = file.current?.files?.[0];
    if (!chosen) return;
    try {
      const done = await uploadMedia(chosen, '');
      if (done.mime !== 'text/vtt') throw new Error(t('media.MediaDetails.captions_have_to_be_a'));
      add(done);
    } finally {
      if (file.current) file.current.value = '';
    }
  });
  const save = (event: Event) => {
    event.preventDefault();
    void attempt(t('media.MediaDetails.saving'), async () => {
      const captions = lines.map((line) => ({ ...line, language: line.language.trim(), label: line.label.trim() }));
      const done = await withApproval('edit', await toAsk('media.describe', item.id, { captions }, () => setLines(before)), (extra) => describeMedia(item.id, { captions }, extra));
      if (!done) return;
      setLines(done.value.captions.map(({ mediaId, language, label, default: first }) => ({ mediaId, language, label, default: first })));
      saved(done.value);
    });
  };
  const unused = library.filter((other) => !lines.some((line) => line.mediaId === other.id));
  const nameOf = (id: string) => library.find((other) => other.id === id)?.name ?? t('media.MediaDetails.captions');
  return (
    <form class="asset-form" aria-label={t('media.MediaDetails.captions')} onSubmit={save}>
      <h4>{t('media.MediaDetails.captions')}</h4>
      {!lines.length && <small>{t('media.MediaDetails.captions_let_people_follow_the')}</small>}
      {lines.map((line, index) => (
        <fieldset key={line.mediaId} class="caption-line" disabled={!!busy}>
          <legend>{nameOf(line.mediaId)}</legend>
          <label>
            {t('media.MediaDetails.language')}
            <input type="text" required maxLength={35} placeholder={t('media.MediaDetails.en_pt_br')} autocapitalize="off" spellcheck={false} value={line.language}
              onInput={(event) => {
                const language = event.currentTarget.value;
                const follows = !line.label || line.label === languageName(line.language);
                edit(index, { language, ...(follows && { label: languageName(language.trim()) }) });
              }} />
          </label>
          <label>
            {t('media.MediaDetails.name_in_the_player')}
            <input type="text" maxLength={60} value={line.label} onInput={(event) => edit(index, { label: event.currentTarget.value })} />
          </label>
          <label class="caption-first">
            <input type="checkbox" checked={line.default}
              onChange={(event) => setLines(lines.map((other, i) => ({ ...other, default: i === index && event.currentTarget.checked })))} />
            {t('media.MediaDetails.shown_from_the_start')}
          </label>
          <button class="asset-action" type="button" aria-label={t('media.MediaDetails.remove_the_captions', { mediaId: nameOf(line.mediaId) })} onClick={() => setLines(lines.filter((_, i) => i !== index))}>{t('media.MediaDetails.remove')}</button>
        </fieldset>
      ))}
      <input ref={file} class="sr-only" type="file" tabIndex={-1} aria-label={t('media.MediaDetails.captions_file')} accept="text/vtt,.vtt" onChange={() => void upload()} />
      <div class="asset-actions">
        <button class="asset-action" type="button" disabled={!!busy} onClick={() => file.current?.click()}>{t('media.MediaDetails.upload_captions')}</button>
        {unused.length > 0 && (
          <select aria-label={t('media.MediaDetails.captions_from_the_library')} value="" disabled={!!busy} onChange={(event) => {
            const chosen = unused.find((other) => other.id === event.currentTarget.value);
            event.currentTarget.value = '';
            if (chosen) add(chosen);
          }}>
            <option value="">{t('media.MediaDetails.from_the_library')}</option>
            {unused.map((other) => <option key={other.id} value={other.id}>{other.name}</option>)}
          </select>
        )}
      </div>
      {errors.note('captions')}
      {errors.rest()}
      {(changed || busy) && <button class="asset-action asset-confirm" type="submit" disabled={!!busy} {...errors.at('captions')}>{busy || t('media.MediaDetails.save_captions')}</button>}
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
    <section class="asset-details" aria-label={t('media.MediaDetails.file_details')}>
      <header>
        <h3 ref={heading} tabIndex={-1}>
          {item.name}
        </h3>
        <Close label={t('media.MediaDetails.close_details')} onClick={close} />
      </header>
      <Preview key={item.id} item={item} />
      <dl>
        <dt>{t('media.MediaDetails.file')}</dt>
        <dd>{facts.join(' · ')}</dd>
        {!saved && item.kind === 'image' && <>
          <dt>{t('media.MediaDetails.alt_text')}</dt>
          <dd>{item.alt || t('media.MediaDetails.no_alt_text')}</dd>
        </>}
        {item.kind === 'image' && <>
          <dt>{t('media.MediaDetails.responsive_sizes')}</dt>
          <dd>
            {item.variants.length
              ? item.variants.map((variant) => variant.width).join(', ') + t('media.MediaDetails.px')
              : t('media.MediaDetails.full_size_only')}
          </dd>
        </>}
      </dl>
      {saved && <Words key={item.id} item={item} saved={saved} leave={leave} />}
      {saved && item.kind === 'video' && <Captions key={item.id} item={item} saved={saved} leave={leave} />}
      <p class="asset-links">
        <a href={item.src} download={item.name}>{t('media.MediaDetails.download')}</a>
        <button type="button" onClick={() => navigator.clipboard.writeText(item.src).then(() => copy(t('media.MediaDetails.copied')), () => copy(item.src))}>{t('media.MediaDetails.copy_the_address')}</button>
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
                {t('media.MediaDetails.delete_anyway')}
              </button>
            </p>
          )}
          <button
            class="asset-action"
            type="button"
            disabled={deleting}
            aria-label={t('media.MediaDetails.delete', { name: item.name })}
            onClick={() => onDelete(false)}
          >
            {deleting ? t('media.MediaDetails.deleting') : t('media.MediaDetails.delete_2')}
          </button>
        </div>
      )}
      <PageUsage key={item.id + '-' + revision} id={item.id} replace={replace} />
    </section>
  );
}
