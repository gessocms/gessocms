import { render } from 'preact';
import { TextSelection } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import tokens from '../tokens.css?inline';
import type { MediaKind } from '../media/formats';
import controls from '../ui/controls.css?inline';
import { unwrap, wrap } from './bare';
import { RichText } from './RichText';
import tools from './richtext.css?inline';
import text from './text.css?inline';
import type { Picture } from './uploads';
import type { Answer } from '../assist/offer';
import { t } from '../words';

/**
 * The writing editor inside the canvas, loaded there as `assets/write.js`. The text is written in
 * the element that shows it, under the styles of the published page. The tools live in a shadow
 * root, so that neither the page nor they change the look of the other.
 */
export interface Place {
  /** The element of the block. It is empty after `stop`. */
  block: HTMLElement;
  /** Where the tools are drawn. */
  tools: HTMLElement;
  html: string;
  /** Where the pointer was, in the window of the canvas. Without it, the end of the text or `all` of it. */
  at: { x: number; y: number } | 'all' | null;
  /** An embed as the canvas shows it. */
  frame(url: string): HTMLElement | null;
  change(html: string, words: number): void;
  undo(redo: boolean): void;
  /** The person is done, by Escape. */
  leave(): void;
  /** Ask the editor around the canvas for a file of one kind from the library, or for a page. */
  ask(what: MediaKind | 'link' | 'ai' | 'ai-part', words?: string): Promise<unknown>;
  upload(file: File): Promise<Picture>;
  /** Nothing holds the text any more: the last file has arrived. */
  settled(): void;
}
export interface Writing {
  /** Show a text that changed somewhere else, as by undo. */
  show(html: string): void;
  /** A file is still going up and would be lost. */
  busy(): boolean;
  stop(): void;
}

const inside = (view: EditorView, at: Place['at']) => {
  const { doc } = view.state;
  if (at === 'all') return TextSelection.between(doc.resolve(0), doc.resolve(doc.content.size));
  if (!at) return TextSelection.atEnd(doc);
  const { x, y } = at;
  const pos = view.posAtCoords({ left: x, top: y });
  return pos ? TextSelection.near(view.state.doc.resolve(pos.pos)) : TextSelection.atEnd(view.state.doc);
};

let sheets: { page: CSSStyleSheet; tools: CSSStyleSheet } | undefined;
function styles() {
  if (sheets) return sheets;
  const page = new CSSStyleSheet();
  const own = new CSSStyleSheet();
  // The fonts of the editor are not loaded in here.
  const vars = (scope: string) => tokens.replace(/:root\s*\{/, scope + '{').replace(/--sans:[^;]*;/, '--sans:system-ui,sans-serif;');
  page.replaceSync(vars('.rt-text') + controls + text.replaceAll('.rt .rt-text', '.rt-text') +
    // It stands on the first line of the code here, which has no room of its own for it.
    '.rt-text.rt-text .rt-code select{background:var(--surface)}' +
    // The invitation to write a caption is in the margin below a picture. The last picture has none:
    // there it takes room, but only while the picture is selected.
    '.rt-text.rt-text .rt-figure:not(.is-selected:last-child)>figcaption.is-empty{position:absolute;top:100%;inset-inline:0;margin-top:.3em}' +
    '.rt-text.rt-text .rt-figure:last-child:not(.is-selected)>figcaption.is-empty{pointer-events:none}' +
    '.rt-text.rt-text .rt-figure:last-child:not(.is-selected)>figcaption.is-empty::before{content:none}');
  own.replaceSync(
    vars(':host') + controls + tools +
      ':host{font:400 13px/1.5 var(--sans);color:var(--ink);letter-spacing:0;text-align:start;user-select:text;-webkit-user-select:text}' +
      '*{box-sizing:border-box}:focus-visible{outline:2px solid var(--focus);outline-offset:2px}' +
      // The canvas may be shown smaller than it is. The tools keep their size.
      '.rt{pointer-events:auto}.rt-float{max-width:calc((100vw - 16px)/var(--z,1));transform:scale(var(--z,1));transform-origin:0 0}' +
      ':is(.rt-find,.rt .rt-notice.rt-notice){position:fixed;left:50%;width:min(400px,calc((100vw - 16px)/var(--z,1)));border:1px solid var(--line);border-radius:8px;background:var(--surface);box-shadow:0 6px 24px #0000001f}' +
      '.rt-find{top:8px;transform:translateX(-50%) scale(var(--z,1));transform-origin:50% 0}' +
      '.rt .rt-notice.rt-notice{bottom:12px;padding:8px 8px 8px 14px;transform:translateX(-50%) scale(var(--z,1));transform-origin:50% 100%}',
  );
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, page];
  return (sheets = { page, tools: own });
}

/** The sandbox of the canvas sends no forms, and does not even say that one was submitted. */
function submits(root: ShadowRoot) {
  const submit = (e: Event, form: HTMLFormElement | null | undefined) => {
    if (!form || e.defaultPrevented) return;
    e.preventDefault();
    form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  };
  root.addEventListener('click', (e) => submit(e, (e.target as Element).closest<HTMLButtonElement>('button[type=submit]')?.form));
  root.addEventListener('keydown', (e) => {
    const { key, target, isComposing } = e as KeyboardEvent;
    if (key === 'Enter' && !isComposing && target instanceof HTMLInputElement) submit(e, target.form);
  }, true);
}

export function write(place: Place): Writing {
  let root = place.tools.shadowRoot;
  if (!root) submits((root = place.tools.attachShadow({ mode: 'open' })));
  root.adoptedStyleSheets = [styles().tools];
  // The editor gives the text this look itself, for as long as it is more than one paragraph.
  place.block.classList.remove('gesso-rich');
  let value = wrap(place.html);
  let uploading = 0;
  const into = root;
  let ai = false;
  // Said by the editor around the canvas once the text is open, to whoever has set up an AI.
  const heard = (e: MessageEvent) => {
    if (e.source !== parent || e.data?.type !== 'gesso:ai') return;
    ai = true;
    draw();
  };
  addEventListener('message', heard);
  const draw = () =>
    render(
      <RichText
        label={t('richtext.inPlace.text_of_this_block')}
        mode="page"
        mount={place.block}
        value={value}
        onChange={(html) => {
          value = html;
          draw();
          place.change(unwrap(html), place.block.textContent?.length ?? 0);
        }}
        onReady={(view) => {
          view.dispatch(view.state.tr.setSelection(inside(view, place.at)));
          view.focus();
        }}
        frame={place.frame}
        onUndo={place.undo}
        onEscape={() => setTimeout(place.leave)}
        onUploading={(count) => {
          const over = uploading > 0 && !count;
          uploading = count;
          if (over) place.settled();
        }}
        onUpload={place.upload}
        askAi={ai ? (html, part) => place.ask(part ? 'ai-part' : 'ai', html) as Promise<Answer | undefined> : undefined}
        pickMedia={(kind) => place.ask(kind) as Promise<Picture | null>}
        pickLink={(words) => place.ask('link', words) as Promise<{ href: string; label: string } | null>}
      />,
      into,
    );
  draw();
  return {
    show(html) {
      value = wrap(html);
      draw();
    },
    busy: () => uploading > 0,
    stop: () => {
      removeEventListener('message', heard);
      render(null, into);
    },
  };
}

(globalThis as { gessoWrite?: typeof write }).gessoWrite = write;
