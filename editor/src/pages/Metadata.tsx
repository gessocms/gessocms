import { useEffect, useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { fieldProblem, useFieldErrors, type FieldErrors } from '../ui/fieldErrors';
import { differs, useUnsaved } from '../ui/unsaved';
import { headers } from './api';
import './metadata.css';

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
  url: string;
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
        if (!controller.signal.aborted) setIssue('Couldn’t load SEO settings.');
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

  const oldSlugs = redirects
    .split('\n')
    .map((slug) => slug.trim())
    .filter(Boolean);
  const dirty = !!snapshot && !!draft && differs({ ...draft, redirects: oldSlugs }, snapshot.metadata);
  const errors = useFieldErrors();
  useUnsaved(dirty);

  useEffect(() => {
    onBusy?.(saving);
  }, [saving]);
  if (!draft || !snapshot) {
    return issue ? (
      <p role="alert">
        {issue} <Button onClick={reload}>Retry</Button>
      </p>
    ) : (
      <p role="status">Loading SEO settings…</p>
    );
  }

  const title = draft.title.trim() || snapshot.title;
  const canonical = draft.canonical.trim();
  const socialImage = draft.social_image.trim();
  const previewUrl = (webUrl(canonical) && canonical) || snapshot.url;
  const host = webUrl(previewUrl)?.hostname;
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
    const complete = 'Use a complete address that starts with https:// or http://';
    if (canonical && (canonical.includes('#') || !webUrl(canonical))) {
      return refuse('canonical', complete + ', without a # part.');
    }
    if (socialImage && !webUrl(socialImage)) return refuse('social_image', complete + '.');
    if (
      oldSlugs.length > 25 ||
      oldSlugs.some((slug) => !/^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/.test(slug))
    ) {
      return refuse(
        'redirects',
        'Use up to 25 old slugs, each 1–64 characters with lowercase letters, numbers and internal hyphens.',
      );
    }
    if (new Set(oldSlugs).size !== oldSlugs.length) return refuse('redirects', 'Enter each old slug once.');
    errors.clear();
    setSaving(true);
    try {
      const response = await fetch(endpoint, {
        method: 'PUT',
        headers: headers(document.cookie),
        body: JSON.stringify({ revision: snapshot.revision, metadata: { ...draft, redirects: oldSlugs } }),
      });
      if (response.status === 409) {
        const detail = await response.json().catch(() => null);
        // The page did not change. Signed in as themselves again, they can still save this.
        setConflict(detail?.error !== 'other_account');
        throw new Error(
          detail?.message || 'The page changed while you were editing. Copy your changes before reloading.',
        );
      }
      if (!response.ok) {
        const detail = await response.json().catch(() => null);
        throw fieldProblem(detail?.field ?? '', detail?.message || 'Couldn’t save SEO settings. Try again.');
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
        <h2>Search and social settings</h2>
        <p>
          Save the draft, then publish the page. Publishing updates its metadata, its redirects and
          sitemap.xml. Previews are estimates.
        </p>
      </header>
      <div class="seo-metadata-layout">
        <fieldset disabled={!writer || saving}>
          <legend>Search metadata</legend>
          {field('title', 'SEO title', 160, false, snapshot.title)}
          {field('description', 'Meta description', 500, true)}
          {field('canonical', 'Canonical URL', 2048, false, snapshot.public_url ? snapshot.url : '')}
          <label class="seo-noindex">
            <input
              type="checkbox"
              checked={draft.noindex}
              onChange={(event) => {
                edited();
                setDraft({ ...draft, noindex: event.currentTarget.checked });
              }}
            />
            Ask search engines to exclude this page
          </label>
        </fieldset>
        <div class="seo-preview">
          <h3>Google search preview</h3>
          <div class="seo-search-result">
            <div class="seo-preview-url">{previewUrl}</div>
            <div class="seo-search-title">{title}</div>
            {draft.description.trim() && (
              <div class="seo-preview-description">{draft.description.trim()}</div>
            )}
          </div>
          {draft.noindex && <p>This draft asks search engines to exclude the page.</p>}
        </div>

        <fieldset disabled={!writer || saving}>
          <legend>Social metadata</legend>
          {field('social_title', 'Social title', 160, false, title)}
          {field('social_description', 'Social description', 500, true, draft.description)}
          {field('social_image', 'Social image URL', 2048, false, 'https://')}
        </fieldset>
        <div class="seo-preview">
          <h3>Social preview</h3>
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
                  {badImage && image === socialImage ? 'Retry image preview' : 'Load image preview'}
                </Button>
              </div>
            ) : webUrl(socialImage) ? (
              <div class="seo-social-image">External image · {webUrl(socialImage)?.hostname}</div>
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
        <legend>Redirects</legend>
        <label class="seo-field">
          <span>Old page slugs</span>
          <textarea
            class="g-input"
            rows={2}
            {...errors.at('redirects', 'redirect-help')}
            value={redirects}
            placeholder="old-post"
            onInput={(event) => {
              edited();
              setRedirects(event.currentTarget.value);
            }}
          />
          {errors.note('redirects')}
        </label>
        <small id="redirect-help">Enter one old slug per line, without slashes. Up to 25.</small>
      </fieldset>
      {writer && (
        <div class="seo-metadata-actions">
          <Button type="submit" variant="primary" disabled={!dirty || saving || conflict}>
            {saving ? 'Saving…' : 'Save SEO draft'}
          </Button>
          {conflict && <Button onClick={reload}>Discard edits and reload</Button>}
          {saved && <span role="status">SEO draft saved.</span>}
          {errors.rest()}
        </div>
      )}
    </form>
  );
}
