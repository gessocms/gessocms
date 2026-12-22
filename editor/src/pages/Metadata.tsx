import { useEffect, useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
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
  label,
  value,
  change,
  limit,
  multiline,
  placeholder,
}: {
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
        />
      ) : (
        <Input
          value={value}
          maxLength={limit}
          placeholder={placeholder}
          onInput={(event) => change(event.currentTarget.value)}
        />
      )}
    </label>
  );
}

export function Metadata({
  id,
  writer,
  onSaved,
  onStatus,
}: {
  id: string;
  writer: boolean;
  onSaved: () => void;
  onStatus?: (dirty: boolean, saving: boolean) => void;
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
  const dirty =
    !!snapshot &&
    !!draft &&
    JSON.stringify({ ...draft, redirects: oldSlugs }) !== JSON.stringify(snapshot.metadata);

  useEffect(() => {
    onStatus?.(dirty, saving);
  }, [dirty, saving]);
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
    if (!conflict) setIssue('');
    setSaved(false);
  }

  function field(key: TextKey, label: string, limit: number, multiline?: boolean, placeholder?: string) {
    return (
      <Field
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
    if (
      canonical.includes('#') ||
      (canonical && !webUrl(canonical)) ||
      (socialImage && !webUrl(socialImage))
    ) {
      setIssue('Use complete HTTP or HTTPS URLs. Remove fragments from the canonical URL.');
      return;
    }
    if (
      oldSlugs.length > 25 ||
      oldSlugs.some((slug) => !/^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/.test(slug))
    ) {
      setIssue(
        'Use up to 25 old slugs, each 1–64 characters with lowercase letters, numbers and internal hyphens.',
      );
      return;
    }
    if (new Set(oldSlugs).size !== oldSlugs.length) {
      setIssue('Enter each old slug once.');
      return;
    }
    setIssue('');
    setSaving(true);
    try {
      const response = await fetch(endpoint, {
        method: 'PUT',
        headers: headers(document.cookie),
        body: JSON.stringify({ revision: snapshot.revision, metadata: { ...draft, redirects: oldSlugs } }),
      });
      if (response.status === 409) {
        const detail = await response.json().catch(() => null);
        setConflict(true);
        throw new Error(
          detail?.message || 'The page changed while you were editing. Copy your changes before reloading.',
        );
      }
      if (!response.ok) {
        const detail = await response.json().catch(() => null);
        throw new Error(detail?.message || 'Couldn’t save SEO settings. Try again.');
      }
      accept(await response.json());
      setSaved(true);
      onSaved();
    } catch (error) {
      setIssue(error instanceof Error ? error.message : 'Couldn’t save SEO settings. Try again.');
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
          Save the draft, publish the page, then export your site to update metadata, redirects and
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
            aria-describedby="redirect-help"
            value={redirects}
            placeholder="old-post"
            onInput={(event) => {
              edited();
              setRedirects(event.currentTarget.value);
            }}
          />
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
          {issue && <span role="alert">{issue}</span>}
        </div>
      )}
    </form>
  );
}
