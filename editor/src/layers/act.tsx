/**
 * Does what somebody asks for with a whole block, on the canvas or in the panel beside it: one more
 * of it, another place, away with it, something new below it, a picture. Loaded as assets/act.js.
 */
import type { ComponentChildren, VNode } from 'preact';
import { useEffect, useId, useRef, useState } from 'preact/hooks';
import CONTENT from 'virtual:blocks/content';
import { blockName, blockOf, type BlockKind } from '../blocks/registry';
import type { Act, Craft } from '../canvas/stage';
import { messageOf } from '../api/message';
import { AskAi, assist } from '../assist/offer';
import { toPicked, uploadMedia, type PickedImage } from '../media/api';
import { kindOfFile } from '../media/formats';
import { loadMediaPicker } from '../media/load';
import { mediaId } from '../media/id';
import type { Anchor } from '../panels/design/anchor';
import { applyAlt, applyDecoration, applyRich, applyText, applyWords, wordsOf } from '../panels/design/content';
import { Popover } from '../panels/design/Popover';
import { loadPalette } from '../collections/loadPalette';
import { loadChooser } from '../sections/AddSection';
import type { GessoHost, Node, Op, Patch } from '../state';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { announce, Notices, withdraw } from '../ui/notice';
import { AddSheet } from './AddSheet';
import type { Tools } from '../actions/list';
import { clipOf, clipped } from './clip';
import { calledIn, againOp, emptyOps, firstWords, isCell, isRow, mayRemove, mayRepeat, outside, placeOf, shiftOp, wholeOf, type Place } from './acts';
import { insertOp, makeBlock, newNodeId } from './blocks';
import { extraText } from './label';
import { alike } from './repeat';
import { t } from '../words';

/** What the canvas does for it. */
export interface Port {
  /** Put the cursor in a block. The words of a `sample` are selected, so typing takes their place. */
  write(id: string, sample?: boolean): void;
  /** Where a block is in the window, once it is drawn. */
  where(id: string): Promise<Anchor>;
  /** From a point on the canvas to the window around it. */
  anchor(x: number, y: number): Anchor;
  /** The keyboard goes from block to block again. */
  focus(): void;
}

type Insert = Extract<Op, { op: 'insert' }>;

let port: Port;
let shown: ComponentChildren = null;
let going: ComponentChildren = null;
let heard = '';
const watchers = new Set<() => void>();
const redraw = () => watchers.forEach((watcher) => watcher());
const show = (view: VNode | null) => {
  shown = view;
  redraw();
};
const close = () => show(null);

/** What it shows over the canvas: menus, questions, uploads and what just happened. */
export function Deeds() {
  const [, draw] = useState(0);
  useEffect(() => {
    const watcher = () => draw((n) => n + 1);
    watchers.add(watcher);
    watcher();
    return () => void watchers.delete(watcher);
  }, []);
  return (
    <>
      {shown}
      {going}
      <div class="sr-only" role="status">{heard}</div>
      <Notices />
    </>
  );
}

const host = (): GessoHost => globalThis.__gesso!;
const tree = () => host().store.getState().page?.root;

/** Put it on the page and go on where somebody writes next. */
function put(op: Insert, sample = false, more: Patch = []): void {
  const { store } = host();
  store.apply([op, ...more]);
  const words = firstWords(op.node);
  store.select((words ?? op.node).id);
  if (words) port.write(words.id, sample);
}

function place(node: Node, at: string | null): Insert | null {
  const root = tree();
  if (!root) return null;
  const near = at && placeOf(root, at);
  return insertOp(root, at, node, !near || !isInside(near), !can('design'));
}

/** In a box that was chosen it goes to the end. A section has a place of its own for it. After anything else, it comes next. */
const isInside = ({ node, parent }: Place) => parent.kind !== 'page' && !!blockOf(node.kind)?.box && node.kind !== 'collection-list' && can('design');

// --- pictures ---------------------------------------------------------------

/** Show a picture in a block, or in a new one below `at`. Returns the block. */
function showPicture(image: PickedImage, at: string | null, replace: boolean): string | null {
  const { store } = host();
  const root = tree();
  const now = root && at ? placeOf(root, at)?.node : undefined;
  if (replace && now?.kind === 'image') {
    store.apply([
      { op: 'set', id: now.id, prop: 'src', value: image.src },
      { op: 'set', id: now.id, prop: 'alt', value: image.alt },
      ...(now.props.decorative ? [{ op: 'unset', id: now.id, prop: 'decorative' } as const] : []),
    ]);
    store.select(now.id);
    return now.id;
  }
  const node = makeBlock('image');
  if (node.kind === 'image') node.props = { src: image.src, alt: image.alt };
  const op = place(node, at);
  if (!op) return null;
  store.apply([op]);
  store.select(node.id);
  return node.id;
}

async function describe(id: string): Promise<void> {
  const anchor = await port.where(id);
  show(<Describe key={id} id={id} anchor={anchor} />);
}

/** Asked beside the picture, as soon as it is there. Kept while it is typed. */
function Describe({ id, anchor }: { id: string; anchor: Anchor }) {
  const { useDoc, findNode } = host();
  const node = useDoc((s) => (s.page ? findNode(s.page.root, id) : undefined));
  const image = node?.kind === 'image' ? node.props : {};
  const plain = !!image.decorative;
  const hint = useId();
  const input = useRef<HTMLTextAreaElement>(null);
  useEffect(() => input.current?.focus(), []);
  return (
    <Popover label={t('layers.act.describe_the_picture')} anchor={anchor} filled={false} beside close={close}>
      <form class="describe" onSubmit={(e) => (e.preventDefault(), close())}>
        <label>
          {t('layers.act.describe_the_picture')}
          <textarea class="g-input" ref={input} rows={2} maxLength={300} value={image.alt ?? ''} disabled={plain} aria-describedby={hint}
            placeholder={t('layers.act.what_somebody_would_miss')}
            onInput={(e) => applyAlt(id, e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return;
              e.preventDefault();
              close();
            }} />
        </label>
        {!plain && mediaId(image.src) && <AskAi want={() => ({ what: 'picture', media: mediaId(image.src)! })} done={(alt) => applyAlt(id, alt)}>{t('assist.offer.describe')}</AskAi>}
        <small id={hint}>{t('layers.act.for_people_who_cannot_see')}</small>
        <label class="is-check">
          <input type="checkbox" checked={plain} onChange={(e) => applyDecoration(id, e.currentTarget.checked)} />
          {t('layers.act.only_decoration')}
        </label>
        <footer><Button type="submit">{t('layers.act.done')}</Button></footer>
      </form>
    </Popover>
  );
}

async function choosePicture(at: string | null, replace: boolean): Promise<void> {
  try {
    const { MediaPicker } = await loadMediaPicker();
    show(
      <MediaPicker
        onClose={close}
        onPick={(image) => {
          close();
          const id = showPicture(image, at, replace);
          // The library knows some already.
          if (id && !image.alt) void describe(id);
        }}
      />,
    );
  } catch {
    announce(t('layers.QuickEdit.couldnt_open_the_media_library'));
  }
}

async function upload(files: File[], at: string | null): Promise<void> {
  const pictures = files.filter((file) => kindOfFile(file) === 'image');
  if (!pictures.length) return announce(t('layers.act.only_pictures_can_be_put'));
  const root = tree();
  let after = at;
  let replace = !!root && !!at && placeOf(root, at)?.node.kind === 'image';
  let bare: string | null = null;
  const stop = new AbortController();
  const say = (file: File, sent: number) => {
    going = (
      <div class="sending" role="status">
        <span>{sent < 1 ? t('layers.act.uploading', { name: file.name }) : t('layers.act.checking', { name: file.name })}</span>
        <progress max={1} value={sent} aria-label={file.name} />
        <Button variant="ghost" onClick={() => stop.abort()}>{t('layers.act.stop')}</Button>
      </div>
    );
    redraw();
  };
  for (const [i, file] of pictures.entries()) {
    try {
      say(file, 0);
      const item = await uploadMedia(file, '', { signal: stop.signal, onProgress: (sent) => say(file, sent) });
      const id = showPicture(toPicked(item), after, replace);
      if (id && !item.alt) bare ??= id;
      after = id ?? after;
      replace = false;
    } catch (cause) {
      if (stop.signal.aborted) break;
      const rest = pictures.slice(i);
      const from = after;
      announce({
        text: t('layers.act.was_not_uploaded', { name: file.name, cause: messageOf(cause) }),
        action: { label: t('layers.act.try_again'), run: () => void upload(rest, from) },
      });
      break;
    }
  }
  going = null;
  redraw();
  if (bare) void describe(bare);
}

// --- adding, taking away, pasting -------------------------------------------

function addTo(at: string | null, { above, instead, search }: { above?: boolean; instead?: boolean; search?: boolean } = {}): void {
  const root = tree();
  if (!root) return;
  const chosen = at ? placeOf(root, at) : undefined;
  const empty = instead && chosen && mayRemove(chosen, can('design')) ? chosen : undefined;
  const near = chosen && (empty ?? outside(root, chosen));
  const beside = above || empty;
  const into = !beside && !!near && (isInside(near) || (near.parent === root && /^(section|container)$/.test(near.node.kind)));
  const first = into ? firstWords(near.node) : undefined;
  const words = near && (extraText(first ?? near.node) || blockName(near.node.kind));
  const failed = () => announce(t('layers.QuickEdit.choose_a_different_place_to'));
  const where = empty ? t('layers.act.it_takes_the_place_of') : !words ? t('layers.QuickEdit.add_to_the_end_of')
    : above ? t('layers.act.it_goes_above', { words }) : into ? t('layers.act.it_goes_into', { words }) : t('layers.act.it_goes_below', { words });
  show(
    <AddSheet
      where={where}
      search={search}
      close={close}
      add={({ kind, start }) => {
        close();
        if (kind === 'image' && !beside) return void choosePicture(at, false);
        const node = makeBlock(kind, undefined, start);
        const op: Insert | null = beside && near ? { op: 'insert', parent: near.parent.id, index: near.index, node } : place(node, at);
        if (!op) return failed();
        put(op, true, empty && [{ op: 'remove', id: empty.node.id }]);
        if (kind === 'image') void choosePicture(node.id, true);
      }}
      addSection={() => void chooseSection(at, above && near?.parent === root)}
    />,
  );
}

async function chooseSection(at: string | null, above = false): Promise<void> {
  try {
    const { Chooser } = await loadChooser();
    const page = host().store.getState().page;
    if (page?.siteId) show(<Chooser root={page.root} selection={at} above={above} site={page.siteId} onAdded={(id) => port.write(id, true)} close={close} />);
  } catch {
    close();
    announce(t('sections.AddSection.couldnt_load_the_sections_try'));
  }
}

/** Say what was done, with the way back. It takes back this step and no other, so it goes with the next one. */
function tellDone(text: string, back: string): void {
  const { store } = host();
  const step = store.lastStep();
  const notice = { text, action: { label: t('layers.act.undo'), run: () => (store.undo(), store.select(back)) } };
  announce(notice);
  const off = store.subscribe(() => {
    if (store.lastStep() === step) return;
    off();
    withdraw(notice);
  });
}

function remove(id: string, say: string): void {
  const { store } = host();
  const root = tree();
  const at = root && placeOf(root, id);
  if (!at) return;
  if (isCell(at)) {
    const ops = emptyOps(at);
    if (!ops.length) return;
    store.apply(ops);
    const [, made] = ops;
    store.select(made?.op === 'insert' ? made.node.id : id);
    return tellDone(say, id);
  }
  const { parent, index } = at;
  const next = parent.children[index + 1] ?? parent.children[index - 1] ?? parent;
  store.apply([{ op: 'remove', id }]);
  store.select(next === root ? null : next.id);
  tellDone(say, id);
}

/** The same once more, with ids of its own. An address on the page is there once, and only a shared part has something to say about pages. */
function twin(node: Node): Node {
  const { anchor: _, shared, ...rest } = node.props as { anchor?: string; shared?: unknown };
  const props = shared && host().store.getState().page?.kind === 'part' ? { ...rest, shared } : rest;
  return { ...node, id: newNodeId(), props, children: node.children.map(twin) } as Node;
}

/** The blocks in what was copied, with ids of their own. */
export function pasted(html: string): Node[] {
  const { isNode } = host();
  return clipped(html).filter((raw): raw is Node => isNode(raw) && raw.kind !== 'page').map(twin);
}

/** The words come along. How they look belongs to the place they come from. */
function asNew(node: Node): Node {
  const plain = makeBlock(node.kind as BlockKind);
  const says = Object.entries(node.props).filter(([name]) => CONTENT.includes(name));
  const children = node.children.filter(({ kind, binding }) => blockOf(kind)?.plain && !binding).map(asNew);
  return { ...plain, props: { ...plain.props, ...Object.fromEntries(says) }, children } as Node;
}

function paste(html: string, at: string | null): void {
  const { store } = host();
  const nodes = pasted(html);
  if (!tree() || !nodes.length) return announce(t('layers.act.this_could_not_be_pasted'));
  const ops: Insert[] = [];
  // All of them are one step, each right after the one before.
  let root = tree()!;
  let after = at;
  for (const node of nodes) {
    let near = after ? placeOf(root, after) : undefined;
    // Beside a cell or a row comes one more row, and anything else after the table.
    if (near) near = wholeOf(root, near);
    if (near && isRow(near) && !near.parent.children.some((other) => alike(other, node))) near = outside(root, near);
    after = near?.node.id ?? null;
    let op: Insert | null = null;
    if (near && (ops.length || near.parent.children.some((other) => alike(other, node)))) {
      op = { op: 'insert', parent: near.parent.id, index: near.index + 1, node };
    } else if (can('design')) {
      op = place(node, after);
    } else if (blockOf(node.kind)?.plain) {
      op = place(asNew(node), after);
    }
    if (!op) return announce(t('layers.act.only_somebody_who_may_change'));
    ops.push(op);
    root = host().applyPatch(root, [op]);
    after = op.node.id;
  }
  store.apply(ops);
  store.select(ops[0]!.node.id);
  if (ops.length > 1) store.set({ also: ops.slice(1).map(({ node }) => node.id) });
}

const COPIED = 'gesso:copied';
/** Room for a long section, and little enough for the storage of every browser. */
const KEPT = 400_000;
function keep(html: string): void {
  try {
    if (html.length <= KEPT) localStorage.setItem(COPIED, html);
    else localStorage.removeItem(COPIED);
  } catch {
    /* The clipboard has it. */
  }
}

/** Put the chosen blocks on the clipboard, from a menu or a panel. On the page the browser asks hands.ts for them. */
function toClipboard(cut: boolean): void {
  const { selection, also = [] } = host().store.getState();
  const root = tree();
  const nodes = root ? inOrder(root, [selection, ...also]) : [];
  if (!nodes.length) return;
  const { html, text } = clipOf(nodes);
  let put = false;
  const fill = (e: ClipboardEvent) => {
    e.preventDefault();
    e.stopImmediatePropagation();
    e.clipboardData?.setData('text/html', html);
    e.clipboardData?.setData('text/plain', text);
    put = !!e.clipboardData;
  };
  addEventListener('copy', fill, true);
  document.execCommand('copy');
  removeEventListener('copy', fill, true);
  keep(html);
  if (!put && !stillCopied()) return announce(t('layers.act.this_browser_does_not_let'));
  if (cut) act({ what: 'cut', id: nodes[0]!.id }, port);
  else hear(t('canvas.hands.copied'));
}
function stillCopied(): string | null {
  try {
    return localStorage.getItem(COPIED);
  } catch {
    return null;
  }
}
/** The chosen ones from top to bottom, without those in another of them. */
const inOrder = (at: Node, ids: (string | null)[]): Node[] => at.children.flatMap((node) => (ids.includes(node.id) ? [node] : inOrder(node, ids)));

/** The same words twice are heard twice. */
const hear = (text: string) => {
  heard = heard === text ? text + '\u00a0' : text;
  redraw();
};

/** Another version of the words of a block, if the person takes one. */
async function suggest(node: Node): Promise<void> {
  if (node.kind !== 'heading' && node.kind !== 'text') return;
  const rich = node.kind === 'text' && !!node.props.rich;
  const { id } = node;
  try {
    const answer = await assist({
      what: 'text',
      form: rich ? 'rich' : node.kind === 'heading' ? 'line' : 'plain',
      text: node.props.rich && !rich ? wordsOf(node.props.text) : node.props.text,
      about: host().store.getState().page?.name,
    });
    // It may have changed or gone meanwhile.
    const now = tree() && host().findNode(tree()!, id);
    if (!answer || !now) return;
    if (now.kind === 'heading') return applyWords(now, answer.text);
    const full = rich ? applyRich(id, answer.text) : (applyText(id, 'text', answer.text), null);
    if (full) announce(full);
  } catch (cause) {
    announce(messageOf(cause));
  }
}

async function leave(to: string): Promise<void> {
  try {
    await host().flushPersist();
    location.assign(to);
  } catch (cause) {
    announce(messageOf(cause));
  }
}

const loadActions = (): Promise<typeof import('../actions/Actions')> => {
  const url = './actions.js';
  return import.meta.env.DEV ? import('../actions/Actions') : import(/* @vite-ignore */ url);
};

const tools: Tools = {
  say: hear,
  tell: (text, back) => (back ? tellDone(text, back) : announce(text)),
  focus: () => port.focus(),
  open: (what) => void (what === 'palette' ? openPalette() : loadActions().then((m) => show(<m.Keys host={host()} tools={tools} close={close} />), lost)),
  copy: toClipboard,
  copied: stillCopied,
  twin,
  menu: (id) => void port.where(id).then(({ left, bottom }) => build({ what: 'menu', id, x: left, y: bottom, outside: true })),
  show,
  close,
};
const lost = () => announce(t('canvas.Canvas.this_could_not_be_opened'));

async function openPalette(): Promise<void> {
  const page = host().store.getState().page;
  if (!page?.siteId) return;
  try {
    const [{ Palette }, m] = await Promise.all([loadPalette(), loadActions()]);
    show(
      <Palette siteId={page.siteId} close={close} here={m.commandsOf(host(), tools)} leave={(url) => void leave(url)}
        newPage={() => document.querySelector<HTMLElement>('.action-list > .new-page')?.click()} />,
    );
  } catch {
    lost();
  }
}

/** What builders ask for with a key, a menu or a handle. Its own file comes with the first of it. */
function build(asked: Craft): void {
  if (asked.what === 'copied') return keep(asked.html);
  void loadActions().then((m) => {
    if (asked.what === 'key') m.press(host(), tools, asked.keys);
    else if (asked.what === 'menu') {
      const { selection, also } = host().store.getState();
      if (asked.id !== selection && !also?.includes(asked.id)) host().store.select(asked.id);
      show(<m.Menu key={`${asked.x} ${asked.y}`} host={host()} tools={tools} anchor={asked.outside ? { left: asked.x, top: asked.y, bottom: asked.y } : port.anchor(asked.x, asked.y)} part={asked.part} close={close} />);
    } else m.craft(host(), tools, asked);
  }, lost);
}

/** A table and its rows take no block from elsewhere: one row would have a cell more than the others. */
const takesNone = (root: Node, box: Node): boolean => box.kind === 'table' || placeOf(root, box.id)?.parent.kind === 'table';

const CRAFT = ['menu', 'key', 'also', 'style', 'zoom', 'copied', 'bench'];

export function act(asked: Act, by: Port): void {
  port = by;
  const h = host();
  const root = tree();
  if (CRAFT.includes(asked.what)) return build(asked as Craft);
  if (!root || !can('edit')) return;
  if (asked.what === 'files') return void upload(asked.files, asked.id);
  if (asked.what === 'paste') return paste(asked.html, asked.id);
  if (asked.what === 'add') return addTo(asked.id, asked);
  if (asked.what === 'section') return void chooseSection(asked.id);
  if (asked.what === 'at') return;
  if (asked.what === 'post') return void leave('?item=' + encodeURIComponent(asked.item));
  const at = 'id' in asked && placeOf(root, asked.id);
  if (!at) return;
  // A cell stays in its row, so the row is what moves and comes again.
  const whole = /^(again|copy|up|down)$/.test(asked.what) ? wholeOf(root, at) : at;
  const { node } = whole;
  // With several chosen, it is about all of them.
  if (h.store.getState().also?.length && /^(cut|remove|up|down)$/.test(asked.what)) {
    return void loadActions().then((m) => m.run(h, tools, asked.what === 'cut' ? 'remove' : asked.what), lost);
  }
  switch (asked.what) {
    case 'again':
      if (mayRepeat(whole)) put(againOp(whole));
      return;
    case 'copy': {
      if (!mayRepeat(whole)) return;
      const copy = twin(node);
      h.store.apply([{ op: 'insert', parent: whole.parent.id, index: whole.index + 1, node: copy }]);
      h.store.select(copy.id);
      return tellDone(t('layers.act.copied', { kind: calledIn(whole) }), node.id);
    }
    case 'up':
    case 'down': {
      const op = shiftOp(root, node.id, asked.what);
      if (op) h.store.apply([op]);
      return;
    }
    case 'move': {
      const same = asked.parent === at.parent.id;
      const box = same ? at.parent : h.findNode(root, asked.parent);
      if (!box || isCell(at) || (!same && (!can('design') || takesNone(root, box))) || h.findNode(node, box.id)) return;
      h.store.apply([{ op: 'move', id: node.id, parent: box.id, index: Math.min(asked.index, box.children.length - Number(same)) }]);
      return;
    }
    case 'cut':
    case 'remove':
      if (!mayRemove(at, can('design'))) return announce(t('layers.act.only_somebody_who_may_change_2'));
      if (isCell(at)) return remove(node.id, t('layers.act.the_cell_is_empty'));
      return remove(node.id, asked.what === 'cut' ? t('layers.act.cut', { kind: calledIn(at) }) : t('layers.act.removed', { kind: calledIn(at) }));
    case 'picture':
      return void choosePicture(node.id, true);
    case 'describe':
      return void describe(node.id);
    case 'ai':
      return void suggest(node);
    case 'part':
      if (node.kind === 'part') {
        // The arrow at the top leads back to this page.
        const from = h.store.getState().page?.id ?? '';
        void leave(`?page=${encodeURIComponent(node.props.part)}&from=${encodeURIComponent(from)}#edit`);
      }
  }
}

