import { useEffect, useRef, useState } from 'preact/hooks';
import type { PickedImage } from '../../media/api';
import type { Node } from '../../state';
import { SelectField } from './fields';
import {
  applyAlt,
  applyHref,
  applyImage,
  applyLevel,
  applyText,
  HEADING_LEVELS,
  hrefError,
  isHeadingLevel,
  loadAllPages,
  pageHref,
  selectedKind,
  type HeadingLevel,
  type PageChoice,
} from './content';
import { host } from './host';

type Picker = typeof import('../../media/MediaPicker').MediaPicker;

const LEVELS = HEADING_LEVELS.map((n) => ({ value: String(n), label: `h${n}` }));

function loadPicker(): Promise<{ MediaPicker: Picker }> {
  const url = './media.js';
  return import.meta.env.DEV ? import('../../media/MediaPicker') : import(/* @vite-ignore */ url);
}

export function ContentFields({ node, canEdit = true }: { node: Node; canEdit?: boolean }) {
  const kind = selectedKind(node);
  const siteId = host().useDoc((s) => s.page?.siteId);
  const storedHref =
    node.kind === 'button' || node.kind === 'link' || node.kind === 'embed' ? (node.props.href ?? '') : '';
  const [href, setHref] = useState(storedHref);
  const [hint, setHint] = useState<string | null>(null);
  const [pages, setPages] = useState<PageChoice[]>([]);
  const [Picker, setPicker] = useState<Picker | null>(null);

  useEffect(() => {
    setHref(storedHref);
    setHint(null);
  }, [node.id, storedHref]);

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

  const id = node.id;
  const commitTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(commitTimer.current), [id]);
  const commitHref = (value: string) => {
    clearTimeout(commitTimer.current);
    const err = applyHref(id, value);
    setHint(err);
  };
  const showText = node.kind === 'text' || node.kind === 'heading' || node.kind === 'link';
  const showLabel = node.kind === 'button';
  if (!kind && !showText && !showLabel) return null;

  return (
    <details class="d-sec" open>
      <summary>Content</summary>
      {showText && (
        <label class="d-row">
          <span>Text</span>
          <textarea
            data-doc-input
            aria-label="Text"
            rows={3}
            value={node.props.text ?? ''}
            disabled={!canEdit}
            onInput={(e) => applyText(id, 'text', e.currentTarget.value)}
          />
        </label>
      )}
      {showLabel && (
        <label class="d-row">
          <span>Label</span>
          <input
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
      {node.kind === 'image' && (
        <>
          <label class="d-row">
            <span>Image</span>
            <button
              type="button"
              class="d-link"
              disabled={!canEdit}
              aria-label={node.props.src ? 'Replace image' : 'Choose image'}
              onClick={() => {
                void loadPicker().then((m) => setPicker(() => m.MediaPicker));
              }}
            >
              {node.props.src ? 'Replace' : 'Choose'}
            </button>
          </label>
          <label class="d-row">
            <span>Alt</span>
            <input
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
      {(node.kind === 'link' || node.kind === 'button' || node.kind === 'embed') && (
        <>
          <label class="d-row">
            <span>URL</span>
            <input
              data-doc-input
              aria-label={
                node.kind === 'button' ? 'Button URL' : node.kind === 'embed' ? 'Embed URL' : 'Link URL'
              }
              placeholder={node.kind === 'embed' ? 'YouTube, Vimeo, Maps, or Calendly URL' : undefined}
              value={href}
              maxLength={2048}
              disabled={!canEdit}
              onInput={(e) => {
                const v = e.currentTarget.value;
                setHref(v);
                setHint(v.trim() ? hrefError(v) : null);
                clearTimeout(commitTimer.current);
                if (!hrefError(v)) commitTimer.current = setTimeout(() => applyHref(id, v), 500);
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
          {hint && (
            <p class="d-hint" role="alert">
              {hint}
            </p>
          )}
        </>
      )}
      {Picker && (
        <Picker
          onPick={(image: PickedImage) => {
            applyImage(id, image.src, image.alt);
            setPicker(null);
          }}
          onClose={() => setPicker(null)}
        />
      )}
    </details>
  );
}
