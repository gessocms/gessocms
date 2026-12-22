import { Fragment, Slice, type Node } from 'prosemirror-model';
import { Plugin, TextSelection } from 'prosemirror-state';
import { isInTable } from 'prosemirror-tables';
import { dropPoint } from 'prosemirror-transform';
import type { EditorView } from 'prosemirror-view';
import { embedUrl, languageOf, linkOf } from './allow';
import { insertEmbed, insertPicture, setLink } from './commands';
import { fullLanguage } from './languages';
import { cleanHtml, looksLikeMarkdown, type PastedImage } from './paste';
import { schema } from './schema';
import type { Uploads } from './uploads';

const isImage = (file: File) => /^image\//.test(file.type);

function toFile({ type, base64, alt }: PastedImage, i: number): File {
  const bytes = Uint8Array.from(atob(base64.replace(/\s/g, '')), (c) => c.charCodeAt(0));
  const name = alt.replace(/[^\p{L}\p{N} _-]/gu, '').trim().slice(0, 60) || `pasted-image-${i + 1}`;
  return new File([bytes], `${name}.${type.replace('image/', '').replace('jpeg', 'jpg').replace('svg+xml', 'svg')}`, { type });
}

/** Whether the HTML holds words, or only the picture that is also there as a file. */
const hasText = (html: string) => !!new DOMParser().parseFromString(html, 'text/html').body.textContent?.trim();

/** Tables cannot stand in tables. What their cells hold can. */
function withoutTables(content: Fragment): Fragment {
  const out: Node[] = [];
  content.forEach((node) => {
    if (node.type !== schema.nodes.table) out.push(node.isTextblock ? node : node.copy(withoutTables(node.content)));
    else node.descendants((cell) => {
      if (!cell.type.spec.tableRole?.includes('cell')) return true;
      withoutTables(cell.content).forEach((block) => void out.push(block));
      return false;
    });
  });
  return Fragment.from(out);
}

export function addPictures(view: EditorView, files: File[], uploads: Uploads) {
  for (const file of files) insertPicture({ upload: uploads.add(file) })(view.state, view.dispatch);
}

function loadMarkdown(): Promise<typeof import('./markdown')> {
  const url = './markdown.js';
  return import.meta.env.DEV ? import('./markdown') : import(/* @vite-ignore */ url);
}

type Options = { uploads: Uploads | null; tell: (message: string) => void };

/** Paste and drop: other programs' HTML, Markdown, addresses, code and pictures. */
export function clipboard({ uploads, tell }: Options): Plugin {
  let rtf = '';
  let plain = false;

  function pictures(view: EditorView, files: File[]): boolean {
    const images = files.filter(isImage);
    if (!files.length) return false;
    if (!uploads) tell('Pictures cannot be added here.');
    else if (!images.length) tell('Only pictures can be added to the text.');
    else {
      if (images.length < files.length) tell('Files that are not pictures were left out.');
      addPictures(view, images, uploads);
    }
    return true;
  }

  function markdown(view: EditorView, text: string) {
    loadMarkdown().then(
      ({ markdownToHtml }) => !view.isDestroyed && view.pasteHTML(markdownToHtml(text)),
      () => !view.isDestroyed && view.pasteText(text),
    );
  }

  return new Plugin({
    props: {
      handleDOMEvents: {
        keydown(_, event) {
          plain = event.shiftKey && event.key.toLowerCase() === 'v';
          return false;
        },
        paste(_, event) {
          rtf = event.clipboardData?.getData('text/rtf') ?? '';
          return false;
        },
        drop() {
          rtf = '';
          return false;
        },
      },
      transformPastedHTML(html) {
        let cleaned: ReturnType<typeof cleanHtml>;
        try {
          cleaned = cleanHtml(html, rtf);
        } catch {
          // What nobody foresaw is still pasted. The schema lets nothing in that is not allowed.
          return html;
        } finally {
          rtf = '';
        }
        // Without uploads there is no place for these pictures.
        const ids = cleaned.images.map((image, i) => {
          try {
            return uploads?.add(toFile(image, i));
          } catch {
            return undefined;
          }
        });
        return cleaned.html.replace(/data-upload="(\d+)"/g, (all, i) => (ids[Number(i)] ? `data-upload="${ids[Number(i)]}"` : ids.length ? '' : all));
      },
      transformPasted: (slice, view) =>
        isInTable(view.state) && slice.content.childCount && slice.content.firstChild?.type !== schema.nodes.table
          ? new Slice(withoutTables(slice.content), Math.min(slice.openStart, 1), Math.min(slice.openEnd, 1))
          : slice,
      handlePaste(view, event) {
        const data = event.clipboardData;
        const asText = plain;
        plain = false;
        if (!data || view.state.selection.$from.parent.type.spec.code) return false;
        const html = data.getData('text/html');
        const text = data.getData('text/plain');
        if (data.files.length && !(html ? hasText(html) : text)) return pictures(view, [...data.files]);
        if (asText || !text) return false;

        const { state } = view;
        const words = text.trim();
        const href = /^(https?:\/\/|mailto:)\S+$/i.test(words) ? linkOf(words) : null;
        if (href) {
          const { empty, $from } = state.selection;
          if (!empty && state.selection instanceof TextSelection && $from.sameParent(state.selection.$to)) {
            return setLink({ href })(state, view.dispatch);
          }
          const alone = $from.parent.type === schema.nodes.paragraph && !$from.parent.content.size;
          if (alone && embedUrl(href)) return insertEmbed(href)(state, view.dispatch);
          if (!html) return setLink({ href }, words)(state, view.dispatch);
        }

        // Visual Studio Code says what it copied.
        const code = data.getData('vscode-editor-data');
        let mode = '';
        try {
          mode = code ? String(JSON.parse(code).mode ?? '') : '';
        } catch {
          mode = '';
        }
        if (mode && mode !== 'markdown' && mode !== 'plaintext' && text.includes('\n')) {
          const language = languageOf(`language-${fullLanguage(mode)}`);
          const block = schema.nodes.code_block.create({ language }, schema.text(text.replace(/\r\n?/g, '\n').replace(/\n+$/, '') || ' '));
          view.dispatch(state.tr.replaceSelectionWith(block).scrollIntoView());
          return true;
        }
        if ((!html || mode === 'markdown') && looksLikeMarkdown(text)) {
          markdown(view, text);
          return true;
        }
        return false;
      },
      handleDrop(view, event, _, moved) {
        const files = [...(event.dataTransfer?.files ?? [])];
        if (moved || !files.length) return false;
        const at = view.posAtCoords({ left: event.clientX, top: event.clientY });
        if (at) {
          const figure = new Slice(Fragment.from(schema.nodes.figure.create({ src: '' })), 0, 0);
          const pos = dropPoint(view.state.doc, at.pos, figure) ?? at.pos;
          view.dispatch(view.state.tr.setSelection(TextSelection.near(view.state.doc.resolve(pos), -1)));
        }
        event.preventDefault();
        view.focus();
        return pictures(view, files);
      },
    },
  });
}
