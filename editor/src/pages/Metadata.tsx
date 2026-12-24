import { google as words } from '../words/google';
import { useEffect, useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors, type FieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { headers } from './api';
import './metadata.css';
import { t } from '../words';

type MetadataValues = {
  title: string;
  description: string;
  canonical: string;
  noindex: boolean;
  social_title: string;
  social_description: string;
  social_image: string;
  redirects: string[];
};

export type Snapshot = {
  revision: string;
  title: string;
  /** Absent for a template, which has no address of its own. */
  url: string | null;
  /** Whether `url` is an address visitors can use. */
  public_url: boolean;
  metadata: MetadataValues;
};
type TextKey = Exclude<keyof MetadataValues, 'noindex' | 'redirects'>;

function webUrl(value: string) {
  try {
    const url = new URL(value);
    if (/^https?:\/\//i.test(value) && !url.username && !url.password) return url;
  } catch {
    return undefined;
  }
}

function Field({
  name,
  errors,
  label,
  value,
  change,
  limit,
  multiline,
  placeholder,
}: {
  name: TextKey;
  errors: FieldErrors;
  label: string;
  value: string;
  change: (value: string) => void;
  limit: number;
  multiline?: boolean;
  placeholder?: string;
}) {
  return (
    <label class="seo-field">
      <span>{label}</span>
      {multiline ? (
        <textarea
          class="g-input"
          rows={2}
          value={value}
          maxLength={limit}
          placeholder={placeholder}
          onInput={(event) => change(event.currentTarget.value)}
          {...errors.at(name)}
        />
      ) : (
        <Input
          value={value}
          maxLength={limit}
          placeholder={placeholder}
          onInput={(event) => change(event.currentTarget.value)}
          {...errors.at(name)}
        />
      )}
      {errors.note(name)}
    </label>
  );
}

export function Metadata({
  id,
  writer,
  onSaved,
  onBusy,
}: {
  id: string;
  writer: boolean;
  onSaved: () => void;
  onBusy?: (saving: boolean) => void;
}) {
  const endpoint = '/api/editor/pages/' + encodeURIComponent(id) + '/seo';
  const [snapshot, setSnapshot] = useState<Snapshot>();
  const [draft, setDraft] = useState<MetadataValues>();
  const [redirects, setRedirects] = useState('');
  const [retry, setRetry] = useState(0);
  const [issue, setIssue] = useState('');
  const [conflict, setConflict] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [image, setImage] = useState('');
  const [badImage, setBadImage] = useState(false);

  function accept(data: Snapshot) {
    setSnapshot(data);
    setDraft(data.metadata);
    setRedirects(data.metadata.redirects.join('\n'));
  }

  useEffect(() => {
    const controller = new AbortController();
    fetch(endpoint, { signal: controller.signal })
      .then((response) => {
        if (!response.ok) throw Error();
        return response.json() as Promise<Snapshot>;
      })
      .then((data) => {
        if (!controller.signal.aborted) accept(data);
      })
      .catch(() => {
        if (!controller.signal.aborted) setIssue(words.failed);
      });
    return () => controller.abort();
  }, [endpoint, retry]);

  function reload() {
    setIssue('');
    errors.clear();
    setConflict(false);
    setSnapshot(undefined);
    setSaved(false);
    setImage('');
    setRetry((current) => current + 1);
  }

  const oldAddresses = redirects
    .split('\n')
    .map((address) => address.trim())
    .filter(Boolean);
  const dirty = !!snapshot && !!draft && differs({ ...draft, redirects: oldAddresses }, snapshot.metadata);
  const errors = useFieldErrors();
  useUnsaved(dirty);

  useEffect(() => {
    onBusy?.(saving);
  }, [saving]);
  if (!draft || !snapshot) {
    return issue ? (
      <p role="alert">
        {issue} <Button onClick={reload}>{t('pages.Metadata.retry')}</Button>
      </p>
    ) : (
      <p role="status">{words.loading}</p>
    );
  }

  const title = draft.title.trim() || snapshot.title;
  const canonical = draft.canonical.trim();
  const socialImage = draft.social_image.trim();
  const previewUrl = (webUrl(canonical) && canonical) || snapshot.url;
  const host = webUrl(previewUrl ?? '')?.hostname;
  function edited() {
    if (!conflict) errors.clear();
    setSaved(false);
  }

  function field(key: TextKey, label: string, limit: number, multiline?: boolean, placeholder?: string) {
    return (
      <Field
        name={key}
        errors={errors}
        label={label}
        value={draft![key]}
        limit={limit}
        multiline={multiline}
        placeholder={placeholder}
        change={(value) => {
          edited();
          if (key === 'social_image') setImage('');
          setDraft({ ...draft!, [key]: value });
        }}
      />
    );
  }

  async function save() {
    if (!writer || saving || conflict || !dirty || !snapshot || !draft) return;
    const refuse = (field: string, message: string) => errors.fail(fieldProblem(field, message));
    const complete = t('pages.Metadata.use_a_complete_address_that');
    if (canonical && (canonical.includes('#') || !webUrl(canonical))) {
      return refuse('canonical', complete + t('pages.Metadata.without_a_part'));
    }
    if (socialImage && !webUrl(socialImage)) return refuse('social_image', complete + '.');
    errors.clear();
    setSaving(true);
    try {
      const response = await fetch(endpoint, {
        method: 'PUT',
        headers: headers(document.cookie),
        body: JSON.stringify({ revision: snapshot.revision, metadata: { ...draft, redirects: oldAddresses } }),
      });
      if (response.status === 409) {
        const detail = await response.json().catch(() => null);
        // The page did not change. Signed in as themselves again, they can still save this.
        setConflict(detail?.error !== 'other_account');
        throw new Error(
          detail?.message || t('pages.Metadata.the_page_changed_while_you'),
        );
      }
      if (!response.ok) {
        const detail = await response.json().catch(() => null);
        throw fieldProblem(detail?.field ?? '', detail?.message || words.saveFailed);
      }
      accept(await response.json());
      setSaved(true);
      onSaved();
    } catch (error) {
      errors.fail(error);
    } finally {
      setSaving(false);
    }
  }

  return (
    <form
      class="seo-metadata"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <header>
        <p>{words.intro}</p>
      </header>
      <div class="seo-metadata-layout">
        <fieldset disabled={!writer || saving}>
          <legend>{words.search}</legend>
          {field('title', words.title, 160, false, snapshot.title)}
          {field('description', words.description, 500, true)}
          {field('canonical', words.canonical, 2048, false, (snapshot.public_url && snapshot.url) || '')}
          <label class="seo-noindex">
            <input
              type="checkbox"
              checked={draft.noindex}
              onChange={(event) => {
                edited();
                setDraft({ ...draft, noindex: event.currentTarget.checked });
              }}
            />
            {words.hide}
          </label>
        </fieldset>
        <div class="seo-preview">
          <h3>{words.search}</h3>
          <div class="seo-search-result">
            <div class="seo-preview-url">{previewUrl}</div>
            <div class="seo-search-title">{title}</div>
            {draft.description.trim() && (
              <div class="seo-preview-description">{draft.description.trim()}</div>
            )}
          </div>
          {draft.noindex && <p>{words.hidden}</p>}
        </div>

        <fieldset disabled={!writer || saving}>
          <legend>{words.sharing}</legend>
          {field('social_title', words.socialTitle, 160, false, title)}
          {field('social_description', words.socialDescription, 500, true, draft.description)}
          {field('social_image', words.socialImage, 2048, false, 'https://')}
        </fieldset>
        <div class="seo-preview">
          <h3>{words.sharing}</h3>
          <div class="seo-social-card">
            {image && image === socialImage && !badImage ? (
              <img src={image} alt="" referrerPolicy="no-referrer" onError={() => setBadImage(true)} />
            ) : webUrl(socialImage)?.origin === location.origin ? (
              <div class="seo-social-image">
                <Button
                  onClick={() => {
                    setBadImage(false);
                    setImage(socialImage);
                  }}
                >
                  {badImage && image === socialImage ? words.retry : words.show}
                </Button>
              </div>
            ) : webUrl(socialImage) ? (
              <div class="seo-social-image">{words.outside(webUrl(socialImage)!.hostname)}</div>
            ) : null}
            <div class="seo-social-copy">
              {host && <div class="seo-preview-url">{host}</div>}
              <strong>{draft.social_title.trim() || title}</strong>
              {(draft.social_description.trim() || draft.description.trim()) && (
                <div class="seo-preview-description">
                  {draft.social_description.trim() || draft.description.trim()}
                </div>
              )}
            </div>
          </div>
        </div>
      </div>

      <fieldset disabled={!writer || saving}>
        <legend>{words.old}</legend>
        <label class="seo-field">
          <span>{words.oldLabel}</span>
          <textarea
            class="g-input"
            rows={2}
            {...errors.at('redirects', 'redirect-help')}
            value={redirects}
            placeholder={t('pages.Metadata.old_post_201905my_posthtml')}
            onInput={(event) => {
              edited();
              setRedirects(event.currentTarget.value);
            }}
          />
          {errors.note('redirects')}
        </label>
        <small id="redirect-help">{words.oldHint}</small>
      </fieldset>
      {writer && (
        <div class="seo-metadata-actions">
          <Button type="submit" variant="primary" disabled={!dirty || saving || conflict}>
            {saving ? words.saving : words.save}
          </Button>
          {conflict && <Button onClick={reload}>{words.reload}</Button>}
          {saved && <span role="status">{words.saved}</span>}
          {errors.rest()}
        </div>
      )}
    </form>
  );
}
