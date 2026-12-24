import { useState } from 'preact/hooks';
import { thumbnail } from '../media/api';
import { Input } from '../ui/controls';
import { TextArea } from './FieldControl';
import { titleField, valueText, type Collection, type Content, type Names, type Value } from './model';
import { SEO } from './wire';
import { t } from '../words';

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
  return <small class="field-help">{t('collections.SearchPanel.of_about_characters', { length, limit })}{length > limit && t('collections.SearchPanel.so_the_end_is_cut')}</small>;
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
        {wrong ? t('collections.SearchPanel.not_saved_until_it_is') : help}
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
  const host = base.replace(/^https?:\/\//, '').replace(/\/.*/, '') || site?.name || t('collections.SearchPanel.your_site');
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
        <figcaption>{t('collections.SearchPanel.in_a_search')}</figcaption>
        {hidden ? <p class="muted">{t('collections.SearchPanel.search_engines_are_asked_to')}</p> : (
          <>
            <small>{host}{path.replace(/\/$/, '').replace(/\//g, ' › ')}</small>
            <strong>{cut(shown.title, LIMIT.title) || t('collections.SearchPanel.untitled')}</strong>
            <span>{cut(shown.description, LIMIT.description) || <em>{t('collections.SearchPanel.search_engines_pick_a_sentence')}</em>}</span>
          </>
        )}
      </figure>
      <figure class="social-card">
        <figcaption>{t('collections.SearchPanel.when_somebody_shares_it')}</figcaption>
        <div>
          {shown.image ? <img src={thumbnail(shown.image)} alt="" />
            : <span class="social-blank">{shown.otherImage ? t('collections.SearchPanel.your_own_image') : t('collections.SearchPanel.no_image')}</span>}
          <small>{host}</small>
          <strong>{cut(shown.socialTitle, 90) || t('collections.SearchPanel.untitled')}</strong>
          {shown.socialDescription && <span>{cut(shown.socialDescription, 120)}</span>}
        </div>
      </figure>
      {field('title', t('collections.SearchPanel.search_title'), usual.title, LIMIT.title, t('collections.SearchPanel.empty_is_used', { name: usual.titleField?.name ?? t('collections.SearchPanel.the_title') }))}
      {field('description', t('collections.SearchPanel.search_description'), usual.description, LIMIT.description,
        usual.descriptionField ? t('collections.SearchPanel.empty_is_used', { name: usual.descriptionField.name }) : t('collections.SearchPanel.one_or_two_sentences_that'))}
      <label class="check">
        <input type="checkbox" disabled={disabled} checked={hidden} onChange={(e) => set('noindex', e.currentTarget.checked || undefined)} />
        <span>{t('collections.SearchPanel.hide_from_search_engines')}<small>{t('collections.SearchPanel.people_with_the_address_can')}</small></span>
      </label>
      <details class="more-fields">
        <summary>{t('collections.SearchPanel.social_networks_and_original_address')}</summary>
        {field('social_title', t('collections.SearchPanel.social_title'), shown.title, undefined, t('collections.SearchPanel.empty_the_search_title_is'))}
        {field('social_description', t('collections.SearchPanel.social_description'), shown.description, undefined, t('collections.SearchPanel.empty_the_search_description_is'))}
        <WebAddress id="social_image" name={t('collections.SearchPanel.social_image')} value={text('social_image')} disabled={disabled} set={(value) => set('social_image', value)}
          help={usual.imageField ? t('collections.SearchPanel.empty_is_used_or_the', { name: usual.imageField.name }) : t('collections.SearchPanel.the_full_address_of_an')} />
        <WebAddress id="canonical" name={t('collections.SearchPanel.original_address')} value={text('canonical')} disabled={disabled} set={(value) => set('canonical', value)}
          help={t('collections.SearchPanel.only_if_the_same_text')} />
      </details>
    </div>
  );
}

