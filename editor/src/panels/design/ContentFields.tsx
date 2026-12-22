import { useEffect, useId, useState } from 'preact/hooks';
import type { PickedImage } from '../../media/api';
import { loadMediaPicker } from '../../media/load';
import { RichTextField } from '../../richtext/Lazy';
import type { Node } from '../../state';
import { SelectField } from './fields';
import {
  applyAlt,
  applyContent,
  applyHref,
  applyImage,
  applyLevel,
  applyRich,
  applyText,
  embedError,
  HEADING_LEVELS,
  isHeadingLevel,
  loadAllPages,
  pageHref,
  selectedKind,
  startRich,
  type HeadingLevel,
  type PageChoice,
} from './content';
import { host } from './host';
import { addresses, bindField, chooseCollection, limitItems, knownCollections, listAround, loadCollections, shows, type Collection } from './lists';

type Picker = typeof import('../../media/MediaPicker').MediaPicker;

const LEVELS = HEADING_LEVELS.map((n) => ({ value: String(n), label: `h${n}` }));

function openCollections(): void {
  void host().flushPersist().then(
    () => location.assign('?tab=Collections'),
    () => alert('Couldn’t save your edits. Check your connection before leaving.'),
  );
}

export function ContentFields({ node, canEdit = true }: { node: Node; canEdit?: boolean }) {
  const kind = selectedKind(node);
  const siteId = host().useDoc((s) => s.page?.siteId);
  const root = host().useDoc((s) => s.page?.root);
  const around = root ? listAround(root, node.id) : null;
  const list = node.kind === 'collection-list' ? node : around;
  const [collections, setCollections] = useState(() => knownCollections(siteId));
  const [listError, setListError] = useState('');
  const storedHref =
    node.kind === 'button' || node.kind === 'link' || node.kind === 'embed' ? (node.props.href ?? '') : '';
  const [href, setHref] = useState(storedHref);
  const [hint, setHint] = useState<string | null>(null);
  const [full, setFull] = useState<string | null>(null);
  const problem = hint ?? (node.kind === 'embed' ? embedError(href) : null);
  const problemId = useId();
  const [pages, setPages] = useState<PageChoice[]>([]);
  const [Picker, setPicker] = useState<Picker | null>(null);
  const openPicker = () => void loadMediaPicker().then((m) => setPicker(() => m.MediaPicker));
  const linked = /^\/media\/([0-9a-f]{64})\./.exec(href)?.[1];
  const [fileName, setFileName] = useState('');
  useEffect(() => {
    setFileName('');
    if (!linked) return;
    const request = new AbortController();
    fetch('/api/editor/media/' + linked, { signal: request.signal })
      .then(async (res) => setFileName(res.ok ? String((await res.json()).name) : res.status === 404 ? 'This file is no longer in the library.' : ''))
      .catch(() => {});
    return () => request.abort();
  }, [linked]);

  useEffect(() => {
    setHref(storedHref);
    setHint(null);
  }, [node.id, storedHref]);
  useEffect(() => setFull(null), [node.id]);

  useEffect(() => {
    if (!siteId || (kind !== 'link' && kind !== 'button')) {
      setPages([]);
      return;
    }
    let live = true;
    loadAllPages(siteId)
      .then((list) => {
        if (live) setPages(list);
      })
      .catch(() => {
        if (live) setPages([]);
      });
    return () => {
      live = false;
    };
  }, [siteId, kind]);

  useEffect(() => {
    if (!siteId || !list) return;
    let live = true;
    setListError('');
    loadCollections(siteId).then(
      (all) => live && setCollections(all),
      () => live && setListError('Couldn’t load collections. Select this block again to retry.'),
    );
    return () => {
      live = false;
    };
  }, [siteId, !list, node.id]);

  const id = node.id;
  const collection = collections?.find((c) => c.slug === list?.binding?.collection);
  const bound = around ? node.binding : undefined;
  const commitHref = (value: string) => setHint(applyHref(id, value));
  const showText = !bound?.field && (node.kind === 'text' || node.kind === 'heading' || node.kind === 'link');
  const rich = showText && node.kind === 'text' && node.props.rich === true;
  const showLabel = !bound?.field && node.kind === 'button';
  if (!kind && node.kind !== 'text' && node.kind !== 'collection-list') return null;
  const options = (fields: { key: string; name: string }[], current?: string) => [
    ...fields.map((f) => ({ value: f.key, label: f.name })),
    ...(current && !fields.some((f) => f.key === current) ? [{ value: current, label: collections ? current + ' (missing)' : current }] : []),
  ];
  const fieldPicker = (label: string, part: 'field' | 'href', fields: Collection['fields'], empty: string) =>
    around?.binding && (fields.length > 0 || bound?.[part]) ? (
      <SelectField
        label={label}
        value={bound?.[part] ?? ''}
        empty={empty}
        options={options(fields, bound?.[part])}
        disabled={!canEdit}
        onChange={(v) => applyContent(bindField(node, around, part, v))}
      />
    ) : null;

  return (
    <details class="d-sec" open>
      <summary>Content</summary>
      {listError && <p class="d-hint" role="alert">{listError}</p>}
      {node.kind === 'collection-list' && around && (
        <p class="d-hint">A list inside another list is not published. Move it out of the outer list.</p>
      )}
      {node.kind === 'collection-list' && (
        <>
          {collections?.length === 0 ? (
            <p class="d-note">This site has no collections yet. Create one to list its items here.</p>
          ) : (
            <SelectField
              label="Collection"
              value={node.binding?.collection ?? ''}
              empty="Choose…"
              options={options(
                (collections ?? []).map((c) => ({ key: c.slug, name: c.name })),
                node.binding?.collection,
              )}
              disabled={!canEdit || !collections}
              onChange={(v) => {
                const next = collections?.find((c) => c.slug === v);
                if (next) applyContent(chooseCollection(node, next));
              }}
            />
          )}
          {node.binding && (
            <label class="d-row">
              <span>Show</span>
              <input
                class="g-input"
                type="number"
                min={1}
                max={1000}
                data-doc-input
                aria-label="Number of items"
                placeholder="All items"
                value={node.binding.list?.limit ?? ''}
                disabled={!canEdit}
                onInput={(e) => applyContent(limitItems(node, e.currentTarget.value))}
              />
            </label>
          )}
          <button type="button" class="d-link d-go" onClick={openCollections}>
            {collections?.length === 0 ? 'Create a collection' : 'Edit items'}
          </button>
        </>
      )}
      {fieldPicker(
        node.kind === 'image' ? 'Image from' : 'Text from',
        'field',
        shows(node.kind, collection?.fields ?? []),
        node.kind === 'image' ? 'A fixed image' : 'Fixed text',
      )}
      {rich && (
        <RichTextField key={id} label="Text" value={node.props.text} bare disabled={!canEdit} error={full}
          onChange={(html) => setFull(applyRich(id, html))} />
      )}
      {showText && !rich && (
        <label class="d-row">
          <span>Text</span>
          <textarea
            class="g-input"
            data-doc-input
            aria-label="Text"
            rows={3}
            value={node.props.text ?? ''}
            disabled={!canEdit}
            onInput={(e) => applyText(id, 'text', e.currentTarget.value)}
          />
        </label>
      )}
      {showText && !rich && node.kind === 'text' && canEdit && (
        <button type="button" class="d-link d-go" onClick={() => startRich(node)}>Add formatting</button>
      )}
      {showLabel && (
        <label class="d-row">
          <span>Label</span>
          <input
            class="g-input"
            data-doc-input
            aria-label="Button label"
            value={node.props.label ?? ''}
            disabled={!canEdit}
            onInput={(e) => applyText(id, 'label', e.currentTarget.value)}
          />
        </label>
      )}
      {node.kind === 'heading' && isHeadingLevel(node.props.level) && (
        <SelectField
          label="Level"
          value={String(node.props.level)}
          options={LEVELS}
          disabled={!canEdit}
          onChange={(v) => {
            const n = Number(v);
            if (isHeadingLevel(n)) applyLevel(id, n as HeadingLevel);
          }}
        />
      )}
      {node.kind === 'image' && !bound?.field && (
        <>
          <label class="d-row">
            <span>Image</span>
            <button
              type="button"
              class="d-link"
              disabled={!canEdit}
              aria-label={node.props.src ? 'Replace image' : 'Choose image'}
              onClick={openPicker}
            >
              {node.props.src ? 'Replace' : 'Choose'}
            </button>
          </label>
          <label class="d-row">
            <span>Alt</span>
            <input
              class="g-input"
              data-doc-input
              aria-label="Alt text"
              value={node.props.alt ?? ''}
              maxLength={300}
              disabled={!canEdit}
              onInput={(e) => applyAlt(id, e.currentTarget.value)}
            />
          </label>
        </>
      )}
      {(node.kind === 'link' || node.kind === 'button') &&
        fieldPicker('Link from', 'href', addresses(collection?.fields ?? []), 'A fixed address')}
      {(node.kind === 'link' || node.kind === 'button' || node.kind === 'embed') && !bound?.href && (
        <>
          <label class="d-row">
            <span>URL</span>
            <input
              class="g-input"
              data-doc-input
              aria-label={
                node.kind === 'button' ? 'Button URL' : node.kind === 'embed' ? 'Embed URL' : 'Link URL'
              }
              placeholder={node.kind === 'embed' ? 'YouTube, Vimeo, Maps, or Calendly URL' : undefined}
              aria-invalid={problem ? true : undefined}
              aria-describedby={problem ? problemId : undefined}
              value={href}
              maxLength={2048}
              disabled={!canEdit}
              onInput={(e) => {
                const v = e.currentTarget.value;
                setHref(v);
                if (v.trim()) commitHref(v);
                else setHint(null);
              }}
              onChange={(e) => commitHref(e.currentTarget.value)}
              onBlur={(e) => commitHref(e.currentTarget.value)}
            />
          </label>
          {pages.length > 0 && (
            <SelectField
              label="Page"
              value={pages.find((p) => pageHref(p.slug) === href)?.id ?? ''}
              options={pages.map((p) => ({ value: p.id, label: p.title }))}
              disabled={!canEdit}
              onChange={(v) => {
                const page = pages.find((p) => p.id === v);
                if (!page) return;
                const next = pageHref(page.slug);
                setHref(next);
                commitHref(next);
              }}
            />
          )}
          {node.kind !== 'embed' && (
            <div class="d-row">
              <span>File</span>
              <button type="button" class="d-link" disabled={!canEdit} aria-label={linked ? 'Link to another file' : 'Link to a file'} onClick={openPicker}>
                {linked ? 'Replace' : 'Choose'}
              </button>
            </div>
          )}
          {fileName && <p class="d-hint">{fileName}</p>}
          {problem && (
            <p class="d-hint" role="alert" id={problemId}>
              {problem}
            </p>
          )}
        </>
      )}
      {Picker && (node.kind === 'image' ? (
        <Picker
          onPick={(image: PickedImage) => {
            applyImage(id, image.src, image.alt);
            setPicker(null);
          }}
          onClose={() => setPicker(null)}
        />
      ) : (
        <Picker
          onChoose={(file) => {
            setHref(file.src);
            commitHref(file.src);
            setPicker(null);
          }}
          onClose={() => setPicker(null)}
        />
      ))}
    </details>
  );
}
