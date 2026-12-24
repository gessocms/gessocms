import { useState } from 'preact/hooks';
import { thumbnail } from '../media/api';
import { Input } from '../ui/controls';
import { TextArea } from './FieldControl';
import { titleField, valueText, type Collection, type Content, type Names, type Value } from './model';
import { google as words } from '../words/google';
import { SEO } from './wire';

export interface SiteInfo {
  name: string;
  url: string | null;
}

/** What search engines and social networks show, from the item, or from what the collection says to use instead. */
export function shownIn(content: Content, collection: Collection, names: Names) {
  const own = (key: string) => (typeof content.seo[key] === 'string' ? (content.seo[key] as string).trim() : '');
  const from = (key: string | null | undefined) => {
    const field = collection.fields.find((f) => f.key === key);
    return { field, text: field ? valueText(field, content.data[field.key], names).replace(/\s+/g, ' ').trim() : '' };
  };
  const { seo } = collection.settings;
  const named = titleField(collection);
  const title = from(seo.title ?? named?.key);
  const description = from(seo.description);
  const image = collection.fields.find((f) => f.key === seo.image);
  const picture = image && content.data[image.key];
  const media = names.media.get(String(Array.isArray(picture) ? picture[0] : picture));
  return {
    title: own('title') || title.text,
    description: own('description') || description.text,
    socialTitle: own('social_title') || own('title') || title.text,
    socialDescription: own('social_description') || own('description') || description.text,
    image: own('social_image') ? undefined : media,
    otherImage: own('social_image'),
    /** What is used while the own texts are empty. */
    usual: { title: title.text, description: description.text, titleField: title.field, descriptionField: description.field, imageField: image },
  };
}

const LIMIT = { title: 60, description: 160 };
const cut = (text: string, length: number) => (text.length > length ? text.slice(0, length - 1).trimEnd() + '…' : text);

function Count({ text, limit }: { text: string; limit: number }) {
  const { length } = [...text];
  if (!length) return null;
  return <small class="field-help">{length} of about {limit} characters{length > limit && ', so the end is cut off'}</small>;
}

const isWebAddress = (text: string) => {
  try {
    const url = new URL(text);
    return /^https?:\/\//i.test(text) && !url.username && !/\s/.test(text);
  } catch {
    return false;
  }
};

/** An address that is saved once it is whole. */
function WebAddress({ id, name, value, set, disabled, help }: {
  id: string; name: string; value: string; set: (value: string | undefined) => void; disabled: boolean; help: string;
}) {
  const [draft, type] = useState<string>();
  const wrong = draft !== undefined && !!draft.trim() && !isWebAddress(draft.trim());
  return (
    <div class="item-field" data-field={SEO + id}>
      <label for={'seo-' + id}>{name}</label>
      <Input id={'seo-' + id} type="url" placeholder="https://" disabled={disabled} value={draft ?? value} aria-describedby={`seo-${id}-note`}
        aria-invalid={wrong || undefined}
        onInput={(e) => {
          const next = e.currentTarget.value;
          type(next);
          if (!next.trim()) set(undefined);
          else if (isWebAddress(next.trim())) set(next.trim());
        }}
        onBlur={() => wrong || type(undefined)} />
      <small id={`seo-${id}-note`} class={wrong ? 'field-error' : 'field-help'}>
        {wrong ? 'Not saved until it is a full address that starts with https://.' : help}
      </small>
    </div>
  );
}

export function SearchPanel({ content, collection, names, site, path, set, disabled, problem }: {
  content: Content;
  collection: Collection;
  names: Names;
  site?: SiteInfo;
  path: string;
  set: (key: string, value: Value | undefined) => void;
  disabled: boolean;
  problem: (path: string) => string | undefined;
}) {
  const shown = shownIn(content, collection, names);
  const { usual } = shown;
  const text = (key: string) => (typeof content.seo[key] === 'string' ? (content.seo[key] as string) : '');
  const base = site?.url?.replace(/\/$/, '') ?? '';
  const host = base.replace(/^https?:\/\//, '').replace(/\/.*/, '') || site?.name || 'your site';
  const hidden = content.seo.noindex === true;
  const field = (key: string, name: string, usually: string, limit: number | undefined, help: string) => (
    <div class="item-field" data-field={SEO + key}>
      <label for={'seo-' + key}>{name}</label>
      <TextArea id={'seo-' + key} rows={1} disabled={disabled} value={text(key)} placeholder={cut(usually, 180) || undefined}
        aria-invalid={!!problem(SEO + key) || undefined} aria-describedby={`seo-${key}-note`}
        change={(value) => set(key, typeof value === 'string' ? value.replace(/\n/g, ' ') : undefined)} />
      <span id={`seo-${key}-note`}>
        {problem(SEO + key) ? <span class="field-error">{problem(SEO + key)}</span>
          : limit && text(key) ? <Count text={text(key)} limit={limit} />
          : <small class="field-help">{help}</small>}
      </span>
    </div>
  );
  return (
    <div class="search-panel">
      <figure class="search-result">
        <figcaption>{words.search}</figcaption>
        {hidden ? <p class="muted">{words.hidden}</p> : (
          <>
            <small>{host}{path.replace(/\/$/, '').replace(/\//g, ' › ')}</small>
            <strong>{cut(shown.title, LIMIT.title) || 'Untitled'}</strong>
            <span>{cut(shown.description, LIMIT.description) || <em>Search engines pick a sentence from the page.</em>}</span>
          </>
        )}
      </figure>
      <figure class="social-card">
        <figcaption>{words.sharing}</figcaption>
        <div>
          {shown.image ? <img src={thumbnail(shown.image)} alt="" />
            : <span class="social-blank">{shown.otherImage ? 'Your own image' : 'No image'}</span>}
          <small>{host}</small>
          <strong>{cut(shown.socialTitle, 90) || 'Untitled'}</strong>
          {shown.socialDescription && <span>{cut(shown.socialDescription, 120)}</span>}
        </div>
      </figure>
      {field('title', words.title, usual.title, LIMIT.title, `Empty: ${usual.titleField?.name ?? 'the title'} is used.`)}
      {field('description', words.description, usual.description, LIMIT.description,
        usual.descriptionField ? `Empty: ${usual.descriptionField.name} is used.` : 'One or two sentences that make people want to read it.')}
      <label class="check">
        <input type="checkbox" disabled={disabled} checked={hidden} onChange={(e) => set('noindex', e.currentTarget.checked || undefined)} />
        <span>{words.hide}<small>People with the address can still open it.</small></span>
      </label>
      <details class="more-fields">
        <summary>Social networks and original address</summary>
        {field('social_title', words.socialTitle, shown.title, undefined, 'Empty: the name in search results is used.')}
        {field('social_description', words.socialDescription, shown.description, undefined, 'Empty: the short description is used.')}
        <WebAddress id="social_image" name={words.socialImage} value={text('social_image')} disabled={disabled} set={(value) => set('social_image', value)}
          help={usual.imageField ? `Empty: ${usual.imageField.name} is used. Or the full address of another image.` : 'The full address of an image. An editor can choose an image field for all of them in the collection settings.'} />
        <WebAddress id="canonical" name={words.canonical} value={text('canonical')} disabled={disabled} set={(value) => set('canonical', value)}
          help="Only if the same text was published somewhere else first." />
      </details>
    </div>
  );
}

