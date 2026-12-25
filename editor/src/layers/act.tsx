/**
 * Does what somebody asks for with a whole block, on the canvas or in the panel beside it: one more
 * of it, another place, away with it, something new below it, a picture. Loaded as assets/act.js.
 */
import type { ComponentChildren, VNode } from 'preact';
import { useEffect, useId, useRef, useState } from 'preact/hooks';
import CONTENT from 'virtual:blocks/content';
import { blockName, blockOf, type BlockKind } from '../blocks/registry';
import type { Act } from '../canvas/stage';
import { messageOf } from '../api/message';
import { AskAi, assist } from '../assist/offer';
import { toPicked, uploadMedia, type PickedImage } from '../media/api';
import { kindOfFile } from '../media/formats';
import { loadMediaPicker } from '../media/load';
import { mediaId } from '../media/id';
import type { Anchor } from '../panels/design/anchor';
import { applyAlt, applyDecoration, applyRich, applyText, applyWords, wordsOf } from '../panels/design/content';
import { Popover } from '../panels/design/Popover';
import { loadChooser } from '../sections/AddSection';
import type { GessoHost, Node, Op } from '../state';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { announce, Notices, withdraw } from '../ui/notice';
import { AddSheet } from './AddSheet';
import { calledIn, againOp, firstWords, mayRemove, mayRepeat, placeOf, shiftOp, type Place } from './acts';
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
}

type Insert = Extract<Op, { op: 'insert' }>;

let port: Port;
let shown: ComponentChildren = null;
let going: ComponentChildren = null;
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
      <Notices />
    </>
  );
}

const host = (): GessoHost => globalThis.__gesso!;
const tree = () => host().store.getState().page?.root;

/** Put it on the page and go on where somebody writes next. */
function put(op: Insert, sample = false): void {
  const { store } = host();
  store.apply([op]);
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

function addTo(at: string | null): void {
  const root = tree();
  if (!root) return;
  const near = at ? placeOf(root, at) : undefined;
  const into = !!near && (isInside(near) || (near.parent === root && /^(section|container)$/.test(near.node.kind)));
  const first = into ? firstWords(near.node) : undefined;
  const words = near && (extraText(first ?? near.node) || blockName(near.node.kind));
  const failed = () => announce(t('layers.QuickEdit.choose_a_different_place_to'));
  show(
    <AddSheet
      where={words ? (into ? t('layers.act.it_goes_into', { words }) : t('layers.act.it_goes_below', { words })) : t('layers.QuickEdit.add_to_the_end_of')}
      close={close}
      add={({ kind, start }) => {
        close();
        if (kind === 'image') return void choosePicture(at, false);
        const op = place(makeBlock(kind, undefined, start), at);
        if (!op) return failed();
        put(op, true);
      }}
      addSection={() => void chooseSection(at)}
    />,
  );
}

async function chooseSection(at: string | null): Promise<void> {
  try {
    const { Chooser } = await loadChooser();
    const page = host().store.getState().page;
    if (page?.siteId) show(<Chooser root={page.root} selection={at} site={page.siteId} onAdded={(id) => port.write(id, true)} close={close} />);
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
  const { parent, index } = at;
  const next = parent.children[index + 1] ?? parent.children[index - 1] ?? parent;
  store.apply([{ op: 'remove', id }]);
  store.select(next === root ? null : next.id);
  tellDone(say, id);
}

/** The same once more, with ids of its own. An address on the page is there once. */
function twin(node: Node): Node {
  const { anchor: _, ...props } = node.props as { anchor?: string };
  return { ...node, id: newNodeId(), props, children: node.children.map(twin) } as Node;
}

/** The block in what was copied, with ids of its own. */
export function pasted(html: string): Node | null {
  const holder = new DOMParser().parseFromString(html, 'text/html').querySelector('[data-gesso]');
  try {
    const raw: unknown = JSON.parse(holder?.getAttribute('data-gesso') ?? '');
    const { isNode } = host();
    if (!isNode(raw) || raw.kind === 'page') return null;
    return twin(raw);
  } catch {
    return null;
  }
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
  const root = tree();
  const node = pasted(html);
  if (!root || !node) return announce(t('layers.act.this_could_not_be_pasted'));
  const near = at ? placeOf(root, at) : undefined;
  let op: Insert | null = null;
  if (near && near.parent.children.some((other) => alike(other, node))) {
    op = { op: 'insert', parent: near.parent.id, index: near.index + 1, node };
  } else if (can('design')) {
    op = place(node, at);
  } else if (blockOf(node.kind)?.plain) {
    op = place(asNew(node), at);
  }
  if (!op) return announce(t('layers.act.only_somebody_who_may_change'));
  store.apply([op]);
  store.select(op.node.id);
}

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

export function act(asked: Act, by: Port): void {
  port = by;
  const h = host();
  const root = tree();
  if (!root || !can('edit')) return;
  if (asked.what === 'files') return void upload(asked.files, asked.id);
  if (asked.what === 'paste') return paste(asked.html, asked.id);
  if (asked.what === 'add') return addTo(asked.id);
  if (asked.what === 'at') return;
  if (asked.what === 'post') return void leave('?item=' + encodeURIComponent(asked.item));
  const at = placeOf(root, asked.id);
  if (!at) return;
  const { node } = at;
  switch (asked.what) {
    case 'again':
      if (mayRepeat(at)) put(againOp(at));
      return;
    case 'copy': {
      if (!mayRepeat(at)) return;
      const copy = twin(node);
      h.store.apply([{ op: 'insert', parent: at.parent.id, index: at.index + 1, node: copy }]);
      h.store.select(copy.id);
      return tellDone(t('layers.act.copied', { kind: calledIn(at) }), node.id);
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
      if (!box || (!same && !can('design')) || h.findNode(node, box.id)) return;
      h.store.apply([{ op: 'move', id: node.id, parent: box.id, index: Math.min(asked.index, box.children.length - Number(same)) }]);
      return;
    }
    case 'cut':
    case 'remove':
      if (!mayRemove(at, can('design'))) return announce(t('layers.act.only_somebody_who_may_change_2'));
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

