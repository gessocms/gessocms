import { useEffect, useId, useState } from 'preact/hooks';
import { pageName } from '../../pages/pageName';
import { canPlug } from '../../canvas/bound';
import type { PickedImage } from '../../media/api';
import { loadMediaPicker } from '../../media/load';
import { RichTextField } from '../../richtext/Lazy';
import type { PartNode } from '../../parts/ops';
import type { Node } from '../../state';
import { useScreen } from '../../ui/loaded';
import { SelectField } from './fields';
import {
  applyAlt,
  applyHref,
  applyImage,
  applyLevel,
  applyRich,
  applyText,
  applyWords,
  embedError,
  HEADING_LEVELS,
  isHeadingLevel,
  loadAllPages,
  pageHref,
  selectedKind,
  startRich,
  wordsOf,
  type HeadingLevel,
  type PageChoice,
} from './content';
import { host } from './host';
import { partSource } from './bind';
import { knownCollections, loadCollections } from './collections';
import { Plug } from './Plug';

type Picker = typeof import('../../media/MediaPicker').MediaPicker;
type ListSettings = typeof import('./ListFields').ListFields;

const LEVELS = HEADING_LEVELS.map((n) => ({ value: String(n), label: `h${n}` }));

function loadListFields(): Promise<{ ListFields: ListSettings }> {
  const url = './listFields.js';
  return import.meta.env.DEV ? import('./ListFields') : import(/* @vite-ignore */ url);
}

function loadPartFields(): Promise<typeof import('../../parts/PartFields')> {
  const url = './partFields.js';
  return import.meta.env.DEV ? import('../../parts/PartFields') : import(/* @vite-ignore */ url);
}

function SharedPart({ node, canEdit }: { node: PartNode; canEdit: boolean }) {
  const { screen, failed } = useScreen(loadPartFields);
  if (screen) return <screen.PartFields node={node} canEdit={canEdit} />;
  return <p class="d-hint" role={failed ? 'alert' : 'status'}>{failed ? 'Couldn’t load the shared part. Select it again to retry.' : 'Loading the shared part…'}</p>;
}

export function ContentFields({ node, canEdit = true }: { node: Node; canEdit?: boolean }) {
  return node.kind === 'part' ? <SharedPart node={node} canEdit={canEdit} /> : <BlockFields node={node} canEdit={canEdit} />;
}

function BlockFields({ node, canEdit }: { node: Exclude<Node, PartNode>; canEdit: boolean }) {
  const kind = selectedKind(node);
  const page = host().useDoc((s) => s.page);
  const siteId = page?.siteId;
  const isList = node.kind === 'collection-list';
  const broken = host().useDoc((s) => s.bound?.problems[node.id]);
  /** Somewhere this block can show an item, or it already does. */
  const can = !!page && canPlug(page, node);
  const [List, setList] = useState<ListSettings | null>(null);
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
    if (!isList) return;
    loadListFields().then((m) => setList(() => m.ListFields), () => setListError('Couldn’t load the settings of this list. Select it again to retry.'));
  }, [isList]);

  useEffect(() => {
    if (!siteId || !(isList || can)) return;
    let live = true;
    setListError('');
    loadCollections(siteId).then(
      (all) => live && setCollections(all),
      () => live && setListError('Couldn’t load collections. Select this block again to retry.'),
    );
    return () => {
      live = false;
    };
  }, [siteId, isList || can, node.id]);

  const id = node.id;
  const commitHref = (value: string) => setHint(applyHref(id, value));
  const showsText = !!partSource(node, 'text');
  const showText = !showsText && (node.kind === 'text' || node.kind === 'heading' || node.kind === 'link');
  const rich = showText && node.kind === 'text' && node.props.rich === true;
  const formatted = showText && node.kind === 'heading' && node.props.rich ? node : null;
  const showLabel = !showsText && node.kind === 'button';
  const hasHref = node.kind === 'link' || node.kind === 'button' || node.kind === 'embed';
  if (!kind && node.kind !== 'text' && !isList) return null;
  const plug = { node, collections, canEdit, can };

  return (
    <details class="d-sec" open>
      <summary>Content</summary>
      {listError && <p class="d-hint" role="alert">{listError}</p>}
      {broken && <p class="d-hint" role="status">{broken}</p>}
      {isList && page && (List ? <List key={id} node={node} page={page} collections={collections} canEdit={canEdit} /> : !listError && <p class="d-note">Loading the settings of this list…</p>)}
      {(showsText || showText || showLabel) && (
        <Plug {...plug} part="text">
          {rich && (
            <RichTextField key={id} label="Text" value={node.props.text} bare disabled={!canEdit} error={full} onUndo={(redo) => (redo ? host().store.redo() : host().store.undo())}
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
                value={formatted ? wordsOf(formatted.props.text) : (node.props.text ?? '')}
                disabled={!canEdit}
                aria-describedby={formatted ? `${problemId}-format` : undefined}
                onInput={(e) => (formatted ? applyWords(formatted, e.currentTarget.value) : applyText(id, 'text', e.currentTarget.value))}
              />
            </label>
          )}
          {formatted && canEdit && <p class="d-note" id={`${problemId}-format`}>This heading has formatting. Typing here removes it; on the page it stays.</p>}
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
        </Plug>
      )}
      {showText && !rich && node.kind === 'text' && canEdit && (
        <button type="button" class="d-link d-go" onClick={() => startRich(node)}>Add formatting</button>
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
      {node.kind === 'image' && (
        <>
          <Plug {...plug} part="image">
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
          </Plug>
          <Plug {...plug} part="alt">
            <label class="d-row">
              <span>Alt</span>
              <input
                class="g-input"
                data-doc-input
                aria-label="Alt text"
                value={node.props.alt ?? ''}
                placeholder={partSource(node, 'image') ? 'From the media library' : undefined}
                maxLength={300}
                disabled={!canEdit || !!partSource(node, 'image')}
                onInput={(e) => applyAlt(id, e.currentTarget.value)}
              />
            </label>
          </Plug>
        </>
      )}
      {node.kind === 'heading' && <Plug {...plug} part="href">
        {/* Words of a heading get their links while they are written. This one is of the whole heading. */}
        {plug.can && <span class="d-row"><span>Link</span><span class="d-none">None</span></span>}
      </Plug>}
      {hasHref && (
        <Plug {...plug} part="href">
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
              options={pages.map((p) => ({ value: p.id, label: pageName(p, pages, (each) => each.title) }))}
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
        </Plug>
      )}
      {node.kind === 'embed' && (showsText || can) && (
        <Plug {...plug} part="text">
          <label class="d-row">
            <span>Title</span>
            <input class="g-input" data-doc-input aria-label="Embed title" value={node.props.text ?? ''} disabled={!canEdit}
              onInput={(e) => applyText(id, 'text', e.currentTarget.value)} />
          </label>
        </Plug>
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
