import type { Node } from 'prosemirror-model';
import { NodeSelection } from 'prosemirror-state';
import type { EditorView, NodeView, NodeViewConstructor } from 'prosemirror-view';
import { embedOf } from '../canvas/embed';
import { fileKind, mediaId } from './allow';
import { LANGUAGES } from './languages';
import type { Uploads } from './uploads';
import { t } from '../words';

type Options = {
  uploads: Uploads | null;
  readOnly: () => boolean;
  /** Ask for another file from the library, to put in the figure at `pos`. */
  replace: ((pos: number) => void) | null;
  frame?: (url: string) => HTMLElement | null;
};

function make<K extends keyof HTMLElementTagNameMap>(tag: K, className = '', text = ''): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (className) el.className = className;
  if (text) el.textContent = text;
  return el;
}

const setAttr = (el: Element, name: string, value: unknown) => {
  if (value === null || value === undefined || value === '') el.removeAttribute(name);
  else el.setAttribute(name, String(value));
};

/** What a figure is about, in words. */
export const nounOf = ({ type, attrs }: Node): string =>
  type.name === 'file' ? (attrs.kind === 'audio' ? t('richtext.views.recording') : attrs.kind === 'video' ? t('richtext.views.video') : t('richtext.views.file')) : type.name === 'figure' ? t('richtext.views.picture') : t('richtext.views.embed');

/** A picture, a film, a recording, a file or an embed with its caption. The caption is ordinary text. */
class FigureView implements NodeView {
  dom = make('figure', 'rt-figure');
  contentDOM = make('figcaption');
  private media = make('div', 'rt-media');
  private shown = '';

  constructor(
    private node: Node,
    private view: EditorView,
    private getPos: () => number | undefined,
    private options: Options,
  ) {
    this.media.contentEditable = 'false';
    this.dom.append(this.media, this.contentDOM);
    this.draw();
  }

  update(node: Node): boolean {
    if (node.type !== this.node.type) return false;
    this.node = node;
    this.draw();
    return true;
  }

  private draw() {
    const { attrs, content, type } = this.node;
    setAttr(this.dom, 'data-size', attrs.size);
    this.contentDOM.dataset.placeholder = t('richtext.views.add_a_caption');
    this.contentDOM.classList.toggle('is-empty', content.size === 0);
    const job = this.options.uploads?.get(attrs.upload);
    const shown = JSON.stringify([attrs, job?.state, job?.error]);
    if (shown === this.shown) return;
    this.shown = shown;
    if (type.name === 'embed') return this.media.replaceChildren(this.embed(attrs.url));
    if (mediaId(attrs.src)) {
      const img = make('img');
      img.draggable = false;
      for (const name of ['src', 'width', 'height']) setAttr(img, name, attrs[name]);
      img.alt = attrs.alt;
      this.media.replaceChildren(img);
      return;
    }
    const kind = fileKind(attrs.src.split(/[?#]/)[0]);
    this.dom.classList.toggle('gesso-file', !!kind && attrs.kind === 'file');
    if (kind) {
      this.media.replaceChildren(attrs.kind === 'file' ? this.file() : this.player());
      return;
    }
    this.media.replaceChildren(this.waiting());
  }

  /** As on the published page. Clicks select it, so its buttons are in the bar above it. */
  private player(): HTMLElement {
    const { kind, src, name, width, height } = this.node.attrs;
    const el = make(kind as 'video' | 'audio');
    el.controls = true;
    el.preload = 'metadata';
    el.tabIndex = -1;
    for (const [key, value] of Object.entries({ src, 'aria-label': name, width, height })) setAttr(el, key, value);
    return el;
  }

  private file(): HTMLElement {
    const { src, name } = this.node.attrs;
    const link = make('a');
    link.append(make('span', '', name), ' ', make('small', '', /\.(\w+)([?#]|$)/.exec(src)?.[1].toUpperCase()));
    return link;
  }

  private embed(url: string): HTMLElement {
    const frame = this.options.frame?.(url);
    if (frame) return frame;
    const card = make('div', 'rt-card');
    card.append(make('strong', '', embedOf(url)?.title ?? t('richtext.views.embed')), make('span', '', url), make('small', '', t('richtext.views.plays_on_the_published_page')));
    return card;
  }

  private waiting(): HTMLElement {
    const { upload, src } = this.node.attrs;
    const job = this.options.uploads?.get(upload);
    const card = make('div', 'rt-card');
    const noun = nounOf(this.node);
    if (job?.state === 'busy' || job?.state === 'done') {
      card.classList.add('is-busy');
      card.append(make('strong', '', t('richtext.views.uploading', { name: job.file.name || noun })));
      return card;
    }
    card.classList.add('is-missing');
    const reason = job
      ? job.error
      : src
        ? t('richtext.views.this_is_on_your_page', { noun, host: new URL(src).host, noun2: noun })
        : t('richtext.views.this_was_not_uploaded', { noun });
    card.append(make('strong', '', job ? t('richtext.views.was_not_uploaded', { name: job.file.name || t('richtext.views.the', { noun }) }) : t('richtext.views.not_included', { noun: noun[0].toUpperCase(), noun2: noun.slice(1) })), make('span', '', reason));
    if (this.options.readOnly()) return card;
    const actions = make('div', 'rt-card-actions');
    const add = (label: string, run: () => void) => {
      const button = make('button', 'g-button', label);
      button.type = 'button';
      button.addEventListener('click', run);
      actions.append(button);
    };
    const { uploads, replace } = this.options;
    if (job) add(t('richtext.views.try_again'), () => uploads?.retry(upload));
    if (replace) add(t('richtext.views.choose_from_library'), () => replace(this.getPos() ?? 0));
    add(t('richtext.views.remove'), () => {
      const pos = this.getPos();
      if (pos !== undefined) this.view.dispatch(this.view.state.tr.delete(pos, pos + this.node.nodeSize));
      this.view.focus();
    });
    card.append(actions);
    return card;
  }

  stopEvent(event: Event): boolean {
    return event.target instanceof HTMLElement && event.target.closest('button') !== null;
  }

  ignoreMutation(m: MutationRecord | { type: 'selection'; target: globalThis.Node }): boolean {
    return m.type !== 'selection' && !this.contentDOM.contains(m.target);
  }

  selectNode() {
    this.dom.classList.add('is-selected');
  }

  deselectNode() {
    this.dom.classList.remove('is-selected');
  }
}

class ItemView implements NodeView {
  dom = make('li');
  contentDOM: HTMLElement;
  private box: HTMLInputElement | null = null;

  constructor(
    private node: Node,
    view: EditorView,
    getPos: () => number | undefined,
    options: Options,
  ) {
    if (node.attrs.checked === null) {
      this.contentDOM = this.dom;
      return;
    }
    const box = make('input');
    box.type = 'checkbox';
    box.disabled = options.readOnly();
    box.setAttribute('aria-label', t('richtext.views.done'));
    box.addEventListener('change', () => {
      const pos = getPos();
      if (pos !== undefined) view.dispatch(view.state.tr.setNodeAttribute(pos, 'checked', box.checked));
      view.focus();
    });
    const label = make('label', 'rt-check');
    label.contentEditable = 'false';
    label.append(box);
    this.contentDOM = make('div');
    this.dom.append(label, this.contentDOM);
    this.box = box;
    this.update(node);
  }

  update(node: Node): boolean {
    if (node.type !== this.node.type || (node.attrs.checked === null) !== (this.box === null)) return false;
    this.node = node;
    if (this.box) {
      this.box.checked = node.attrs.checked;
      this.dom.dataset.checked = String(node.attrs.checked);
    }
    return true;
  }

  stopEvent(event: Event): boolean {
    return event.target === this.box;
  }

  ignoreMutation(m: MutationRecord | { type: 'selection'; target: globalThis.Node }): boolean {
    return m.type !== 'selection' && !this.contentDOM.contains(m.target);
  }
}

class CodeView implements NodeView {
  dom = make('div', 'rt-code');
  contentDOM = make('code');
  private select = make('select');

  constructor(
    private node: Node,
    view: EditorView,
    getPos: () => number | undefined,
    options: Options,
  ) {
    const { select } = this;
    select.setAttribute('aria-label', t('richtext.views.code_language'));
    select.contentEditable = 'false';
    select.disabled = options.readOnly();
    for (const [value, name] of LANGUAGES) select.append(new Option(name, value));
    select.addEventListener('change', () => {
      const pos = getPos();
      if (pos !== undefined) view.dispatch(view.state.tr.setNodeAttribute(pos, 'language', select.value));
      view.focus();
    });
    const pre = make('pre');
    pre.spellcheck = false;
    pre.append(this.contentDOM);
    this.dom.append(select, pre);
    this.update(node);
  }

  update(node: Node): boolean {
    if (node.type !== this.node.type) return false;
    this.node = node;
    const { language } = node.attrs;
    if (![...this.select.options].some((o) => o.value === language)) this.select.append(new Option(language, language));
    this.select.value = language;
    return true;
  }

  stopEvent(event: Event): boolean {
    return event.target === this.select;
  }

  ignoreMutation(m: MutationRecord | { type: 'selection'; target: globalThis.Node }): boolean {
    return m.type !== 'selection' && !this.contentDOM.contains(m.target);
  }
}

/** A table in a box that scrolls, as on the published page. */
class TableView implements NodeView {
  dom = make('div', 'gesso-table');
  contentDOM = make('tbody');

  constructor(private node: Node) {
    const table = make('table');
    table.append(this.contentDOM);
    this.dom.append(table);
  }

  update(node: Node): boolean {
    if (node.type !== this.node.type) return false;
    this.node = node;
    return true;
  }
}

/** Text that folds out, open while it is written. */
class FoldView implements NodeView {
  dom = make('div', 'rt-fold');
  contentDOM = this.dom;
}

/** The line of a fold, or a button: words that say what is missing while there are none. */
class LineView implements NodeView {
  dom: HTMLElement;
  contentDOM: HTMLElement;

  constructor(private node: Node) {
    const button = node.type.name === 'button';
    this.dom = this.contentDOM = make(button ? 'a' : 'div', button ? '' : 'rt-fold-line');
    if (button) (this.dom = make('p')).append(this.contentDOM);
    this.contentDOM.dataset.placeholder = button ? t('richtext.views.button_text') : t('richtext.views.fold_line');
    this.draw();
  }

  update(node: Node): boolean {
    if (node.type !== this.node.type) return false;
    this.node = node;
    this.draw();
    return true;
  }

  private draw() {
    this.contentDOM.classList.toggle('is-empty', !this.node.content.size);
    if (this.node.type.name === 'button') this.dom.dataset.button = this.node.attrs.look;
  }
}

export function nodeViews(options: Options): Record<string, NodeViewConstructor> {
  const figure: NodeViewConstructor = (node, view, getPos) => new FigureView(node, view, getPos, options);
  return {
    figure,
    file: figure,
    embed: figure,
    list_item: (node, view, getPos) => new ItemView(node, view, getPos, options),
    code_block: (node, view, getPos) => new CodeView(node, view, getPos, options),
    table: (node) => new TableView(node),
    details: () => new FoldView(),
    summary: (node) => new LineView(node),
    button: (node) => new LineView(node),
  };
}

export const isFigure = (node: Node) => ['figure', 'file', 'embed'].includes(node.type.name);
export const selectedFigure = (selection: unknown): selection is NodeSelection =>
  selection instanceof NodeSelection && isFigure(selection.node);
