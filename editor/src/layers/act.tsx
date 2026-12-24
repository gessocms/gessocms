/**
 * Does what somebody asks for with a whole block, on the canvas or in the panel beside it: one more
 * of it, another place, away with it, something new below it, a picture. Loaded as assets/act.js.
 */
import type { ComponentChildren, VNode } from 'preact';
import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { blockName, blockOf, type BlockKind } from '../blocks/registry';
import type { Act } from '../canvas/stage';
import { messageOf } from '../api/request';
import { toPicked, uploadMedia, type PickedImage } from '../media/api';
import { kindOfFile } from '../media/formats';
import { loadMediaPicker } from '../media/load';
import type { Anchor } from '../panels/design/anchor';
import { Popover } from '../panels/design/Popover';
import { sectionOp } from '../sections/catalogue';
import type { GessoHost, Node, Op } from '../state';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { announce, Notices } from '../ui/notice';
import { AddSheet } from './AddSheet';
import { againOp, firstWords, mayRemove, mayRepeat, placeOf, shiftOp } from './acts';
import { insertOp, makeBlock, newNodeId } from './blocks';
import { extraText } from './label';
import { alike } from './repeat';
import { t } from '../words';

/** What the canvas does for it. */
export interface Port {
  /** Put the cursor in a block. */
  write(id: string): void;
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
function put(op: Insert): void {
  const { store } = host();
  store.apply([op]);
  const words = firstWords(op.node);
  store.select((words ?? op.node).id);
  if (words) port.write(words.id);
}

function place(node: Node, at: string | null): Insert | null {
  const root = tree();
  if (!root) return null;
  const near = at && placeOf(root, at);
  // In a box that was chosen it goes to the end. After anything else, it comes next.
  const inside = near && !!blockOf(near.node.kind)?.box && near.node.kind !== 'collection-list' && can('design');
  return insertOp(root, at, node, !inside);
}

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

/** Asked beside the picture, as soon as it is there. */
function Describe({ id, anchor }: { id: string; anchor: Anchor }) {
  const { store, findNode } = host();
  const node = findNode(tree()!, id);
  const image = node?.kind === 'image' ? node.props : {};
  const [words, setWords] = useState(image.alt ?? '');
  const [plain, setPlain] = useState(!!image.decorative);
  const hint = useId();
  const latest = useRef({ words, plain });
  latest.current = { words, plain };
  const input = useRef<HTMLTextAreaElement>(null);
  useEffect(() => input.current?.focus(), []);
  // However it is left, what was written stays.
  useEffect(() => () => {
    const { words, plain } = latest.current;
    const now = tree() && findNode(tree()!, id);
    if (now?.kind !== 'image') return;
    const alt = plain ? '' : words.trim();
    const patch: Op[] = [];
    if (alt !== (now.props.alt ?? '')) patch.push({ op: 'set', id, prop: 'alt', value: alt });
    if (plain !== !!now.props.decorative) patch.push(plain ? { op: 'set', id, prop: 'decorative', value: true } : { op: 'unset', id, prop: 'decorative' });
    if (patch.length) store.apply(patch);
  }, []);
  return (
    <Popover label={t('layers.act.describe_the_picture')} anchor={anchor} filled={false} close={close}>
      <form class="describe" onSubmit={(e) => (e.preventDefault(), close())}>
        <label>
          {t('layers.act.describe_the_picture')}
          <textarea class="g-input" ref={input} rows={2} maxLength={300} value={words} disabled={plain} aria-describedby={hint}
            placeholder={t('layers.act.what_somebody_would_miss')}
            onInput={(e) => setWords(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return;
              e.preventDefault();
              close();
            }} />
        </label>
        <small id={hint}>{t('layers.act.for_people_who_cannot_see')}</small>
        <label class="is-check">
          <input type="checkbox" checked={plain} onChange={(e) => setPlain(e.currentTarget.checked)} />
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
  const near = at ? placeOf(root, at)?.node : undefined;
  const words = near && (extraText(near) || blockName(near.kind));
  const failed = () => announce(t('layers.QuickEdit.choose_a_different_place_to'));
  show(
    <AddSheet
      where={words ? t('layers.act.it_goes_below', { words }) : t('layers.QuickEdit.add_to_the_end_of')}
      close={close}
      add={(kind: BlockKind) => {
        close();
        if (kind === 'image') return void choosePicture(at, false);
        const op = place(makeBlock(kind), at);
        if (!op) return failed();
        put(op);
      }}
      addSection={(id) => {
        close();
        const op = sectionOp(root, at, id);
        if (!op) return announce(t('layers.QuickEdit.this_section_could_not_be'));
        put(op);
      }}
    />,
  );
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
  announce({ text: say, action: { label: t('layers.act.undo'), run: () => (store.undo(), store.select(id)) } });
}

/** The block in what was copied, with ids of its own. */
export function pasted(html: string): Node | null {
  const holder = new DOMParser().parseFromString(html, 'text/html').querySelector('[data-gesso]');
  try {
    const raw: unknown = JSON.parse(holder?.getAttribute('data-gesso') ?? '');
    const { isNode } = host();
    if (!isNode(raw) || raw.kind === 'page') return null;
    const fresh = (node: Node): Node => {
      const { anchor, ...props } = node.props as { anchor?: string };
      return { ...node, id: newNodeId(), props, children: node.children.map(fresh) } as Node;
    };
    return fresh(raw);
  } catch {
    return null;
  }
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
    op = node.kind === 'section' ? { op: 'insert', parent: root.id, index: sectionAfter(root, at), node } : place(node, at);
  } else if (blockOf(node.kind)?.plain) {
    // The words come along. How they look belongs to the place they come from.
    const plain = makeBlock(node.kind as BlockKind);
    const { text, label, src, alt, href, rich } = node.props as Record<string, unknown>;
    const says = Object.entries({ text, label, src, alt, href, rich }).filter(([, value]) => value !== undefined);
    plain.props = { ...plain.props, ...Object.fromEntries(says) } as never;
    op = place(plain, at);
  }
  if (!op) return announce(t('layers.act.only_somebody_who_may_change'));
  store.apply([op]);
  store.select(op.node.id);
}

const sectionAfter = (root: Node, at: string | null) => {
  const i = root.children.findIndex((child) => child.id === at || !!placeOf(child, at));
  return i < 0 ? root.children.length : i + 1;
};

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
  const at = placeOf(root, asked.id);
  if (!at) return;
  const { node } = at;
  switch (asked.what) {
    case 'again':
      if (mayRepeat(at)) put(againOp(at));
      return;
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
      return remove(node.id, asked.what === 'cut' ? t('layers.act.cut', { kind: blockName(node.kind) }) : t('layers.act.removed', { kind: blockName(node.kind) }));
    case 'picture':
      return void choosePicture(node.id, true);
    case 'describe':
      return void describe(node.id);
    case 'part':
      if (node.kind === 'part') void leave('?page=' + encodeURIComponent(node.props.part) + (can('design') ? '#design' : ''));
  }
}

