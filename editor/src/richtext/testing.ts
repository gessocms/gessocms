import { TextSelection } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import type { Block } from './slash';
import type { Uploads } from './uploads';
import { createView, type ViewOptions } from './view';

/** An editor in a test document, with what a person does to it as functions. */
export function editor(value = '', options: Partial<ViewOptions> & { uploads?: Uploads | null; blocks?: () => Block[] } = {}) {
  const view = createView({
    value, uploads: null, slashId: 'blocks', blocks: () => [], placeholder: () => '', readOnly: () => false, attributes: () => ({}),
    replace: null, tell: () => {}, onKey: () => false, onUpdate: () => {}, ...options,
  });
  document.body.append(view.dom);
  return {
    view,
    type(text: string) {
      for (const char of text) {
        const { from, to } = view.state.selection;
        const insert = () => view.state.tr.insertText(char, from, to);
        if (!view.someProp('handleTextInput', (f) => (f as (...args: unknown[]) => boolean | void)(view, from, to, char, insert))) view.dispatch(insert());
      }
    },
    press(key: string, mods: KeyboardEventInit = {}) {
      const event = new KeyboardEvent('keydown', { key, ...mods, bubbles: true, cancelable: true });
      return !!view.someProp('handleDOMEvents', (h) => h.keydown?.call(null as never, view, event)) || !!view.someProp('handleKeyDown', (f) => f(view, event));
    },
    paste(data: Record<string, string>, files: File[] = []) {
      const event = { clipboardData: { getData: (type: string) => data[type] ?? '', files }, preventDefault() {} } as unknown as ClipboardEvent;
      view.someProp('handleDOMEvents', (h) => h.paste?.call(null as never, view, event));
      if (data['text/html']) view.pasteHTML(data['text/html'], event);
      else view.pasteText(data['text/plain'] ?? '', event);
    },
    /** Put the cursor after `text`, or select from it to the end of `to`. */
    select(text: string, to?: string) {
      const start = (words: string) => {
        let at = -1;
        view.state.doc.descendants((node, pos) => {
          const i = node.isText ? (node.text ?? '').indexOf(words) : -1;
          if (at < 0 && i >= 0) at = pos + i;
        });
        if (at < 0) throw new Error(`no ${words}`);
        return at;
      };
      const from = to === undefined ? start(text) + text.length : start(text);
      view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, from, to === undefined ? from : start(to) + to.length)));
    },
  };
}

export type Editor = ReturnType<typeof editor>;
export const run = (view: EditorView, command: (s: EditorView['state'], d: EditorView['dispatch'], v: EditorView) => boolean) =>
  command(view.state, view.dispatch, view);
