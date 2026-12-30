/**
 * The tools for whole blocks on the canvas: the bar at a selected block, "Add another price" at the
 * end of what repeats, moving with the pointer, and the keyboard. Loaded into the sandbox of the
 * canvas as `assets/hands.js`. It lies over the page and never changes how the page looks.
 */
import { blockOf } from '../blocks/registry';
import { calledIn, emptyOps, entryOf, firstWords, isCell, mayRemove, mayRepeat, placeOf, repeats, shiftOp, wholeOf, wordOf, type Place } from '../layers/acts';
import { clipOf, MARK } from '../layers/clip';
import { extraText } from '../layers/label';
import type { Node } from '../state/types';
import tokens from '../tokens.css?inline';
import { t } from '../words';
import { format, link } from './format';
import { ours } from './keys';
import { blockLabel } from './kinds';
import sheet from './hands.css?inline';
import type { Act, Hands, Stage } from './stage';

const ICONS = {
  grip: 'M6 3.5h.01M10 3.5h.01M6 8h.01M10 8h.01M6 12.5h.01M10 12.5h.01',
  add: 'M8 3v10M3 8h10',
  copy: 'M5.5 5.5h8v8h-8zM10.5 5.5v-3h-8v8h3',
  whole: 'M2.5 2.5h11v11h-11zM5.5 6.5h5M5.5 9.5h3',
  up: 'M8 13V3M4 7l4-4 4 4',
  down: 'M8 3v10M4 9l4 4 4-4',
  left: 'M13 8H3M7 4 3 8l4 4',
  right: 'M3 8h10M9 4l4 4-4 4',
  remove: 'M3 4.5h10M6.5 4.5v-2h3v2M4.5 4.5l.5 9h6l.5-9',
  picture: 'M2.5 3.5h11v9h-11zM2.5 10.5l3-3 3 3 2-2 3 3M10.5 6h.01',
  ai: 'M7 2.5l1.3 3.7L12 7.5 8.3 8.8 7 12.5 5.7 8.8 2 7.5l3.7-1.3zM12.5 10.5v4M10.5 12.5h4',
  open: 'M6 3H3v10h10v-3M9 3h4v4M13 3 7 9',
  tools: 'M3.5 8h.01M8 8h.01M12.5 8h.01',
  turn: 'M3 4.5v-1.5h10v1.5M8 3v10M6 13h4',
  align: 'M2.5 3.5h11M4.5 6.5h7M2.5 9.5h11M4.5 12.5h7',
  twice: 'M5.5 5.5h8v8h-8zM10.5 5.5v-3h-8v8h3M9.5 7.5v4M7.5 9.5h4',
  bold: 'M5 3h4a2.4 2.4 0 0 1 0 5H5zM5 8h4.6a2.5 2.5 0 0 1 0 5H5z',
  italic: 'M7 3h4.5M4.5 13H9M9.3 3 6.7 13',
  link: 'M6.7 9.3a2.7 2.7 0 0 0 3.8 0l2-2a2.7 2.7 0 0 0-3.8-3.8l-.7.7M9.3 6.7a2.7 2.7 0 0 0-3.8 0l-2 2a2.7 2.7 0 0 0 3.8 3.8l.7-.7',
};
const NS = 'http://www.w3.org/2000/svg';
/** Between the entries of a box and "Add another price". */
const GAP = 12;
/** How close to the edge of the window a dragged block makes the page move on. */
const EDGE = 48;

function icon(name: keyof typeof ICONS): SVGSVGElement {
  const svg = document.createElementNS(NS, 'svg');
  for (const [key, value] of Object.entries({ width: '16', height: '16', viewBox: '0 0 16 16', 'aria-hidden': 'true' })) svg.setAttribute(key, value);
  const path = document.createElementNS(NS, 'path');
  path.setAttribute('d', ICONS[name]);
  if (name === 'grip' || name === 'tools') path.setAttribute('stroke-width', '2.4');
  svg.append(path);
  return svg;
}

function make<K extends keyof HTMLElementTagNameMap>(tag: K, name = '', attrs: Record<string, string> = {}): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (name) el.className = name;
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
  return el;
}

/** Every block from top to bottom. Those of a shared part belong to the part. */
export function inOrder(root: Node): Node[] {
  return root.children.flatMap((node) => [node, ...(node.kind === 'part' ? [] : inOrder(node))]);
}

/** The boxes that say what their entries are called. `outer` ones are in no other. */
export function repeating(root: Node, outer = true): { box: Node; outer: boolean }[] {
  return root.children.flatMap((box) => {
    if (box.kind === 'part') return [];
    const own = !!repeats(box) && box.children.length > 0;
    return [...(own ? [{ box, outer }] : []), ...repeating(box, outer && !own)];
  });
}

export interface Drop {
  parent: string;
  index: number;
  line: { x: number; y: number; width: number; height: number };
}

type Spot = [x: number, y: number];
type Rect = Pick<DOMRect, 'left' | 'top' | 'right' | 'bottom'>;

const edges = ({ left, top, right, bottom }: Rect): Rect => ({ left, top, right, bottom });
const meet = (a: Rect, b: Rect) => a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;

/** Between which of the blocks in a box the pointer is, and where the line shows it. */
export function gapAt(boxes: Rect[], x: number, y: number): { index: number; line: Drop['line'] } | null {
  let best = -1;
  let far = Infinity;
  boxes.forEach((r, i) => {
    const distance = Math.hypot(Math.max(r.left - x, 0, x - r.right), Math.max(r.top - y, 0, y - r.bottom));
    if (distance < far) [best, far] = [i, distance];
  });
  if (best < 0) return null;
  const r = boxes[best];
  // Side by side with the one before or after it.
  const beside = [boxes[best - 1], boxes[best + 1]].some((o) => o && o.top < r.bottom && o.bottom > r.top);
  const after = beside ? x > (r.left + r.right) / 2 : y > (r.top + r.bottom) / 2;
  const next = boxes[after ? best + 1 : best - 1];
  // In the middle of the space to its neighbour in the same row or column.
  const middle = (own: number, other: number | undefined) => (other === undefined || Math.abs(other - own) > 120 ? own + (after ? 4 : -4) : (own + other) / 2);
  if (beside) {
    const near = next && next.top < r.bottom && next.bottom > r.top ? next : undefined;
    const at = middle(after ? r.right : r.left, near && (after ? near.left : near.right));
    return { index: best + Number(after), line: { x: at - 1.5, y: r.top, width: 3, height: r.bottom - r.top } };
  }
  const at = middle(after ? r.bottom : r.top, next && (after ? next.top : next.bottom));
  return { index: best + Number(after), line: { x: r.left, y: at - 1.5, width: r.right - r.left, height: 3 } };
}

/** Whether a block may stand in a box. A list in a list is not published. */
function fits(box: Node, around: Node[], node: Node): boolean {
  if (box.kind !== 'page' && !blockOf(box.kind)?.box) return false;
  // A table and its rows take nothing from elsewhere.
  if (box.kind === 'table' || around.at(-1)?.kind === 'table') return false;
  return node.kind !== 'collection-list' || ![...around, box].some((each) => each.kind === 'collection-list');
}

/** Where Tab goes from a text in a table: to the cell after or before it. At the end, the row to repeat. */
export function cellBeside(tree: Node, id: string, step: 1 | -1): { cell?: Node; row?: Node } | null {
  const at = placeOf(tree, id);
  const chain = at && [...at.around, at.node];
  const table = chain?.map(({ kind }) => kind).lastIndexOf('table') ?? -1;
  if (!chain || table < 0) return null;
  const rows = chain[table].children;
  const cells = rows.flatMap(({ children }) => children);
  const now = cells.indexOf(chain[table + 2]);
  // A picture or a line has no words. The one behind it does.
  const cell = now < 0 ? undefined : (step > 0 ? cells.slice(now + 1) : cells.slice(0, now).reverse()).map(firstWords).find(Boolean);
  return now < 0 ? null : cell ? { cell } : step > 0 ? { row: rows.at(-1) } : {};
}

export function hands(stage: Stage): Hands {
  const host = make('div');
  host.id = 'hands';
  const root = host.attachShadow({ mode: 'open' });
  const style = new CSSStyleSheet();
  // The fonts of the editor are not loaded in here.
  style.replaceSync(tokens.replace(/:root\s*\{/, ':host{').replace(/--sans:[^;]*;/, '--sans:system-ui,sans-serif;') + sheet);
  root.adoptedStyleSheets = [style];

  const keys = make('div', 'keys', { tabindex: '0', role: 'application', 'aria-label': t('canvas.hands.blocks_of_the_page'), 'aria-keyshortcuts': t('canvas.hands.controlenter_metaenter') });
  const said = make('div', 'said', { role: 'status' });
  const bar = make('div', 'bar', { role: 'toolbar' });
  const reasons = make('p', 'reason', { hidden: '' });
  const into = make('div', 'into');
  const line = make('div', 'place');
  bar.hidden = into.hidden = line.hidden = true;
  const more = make('div');
  // The tools come last, so they lie on top.
  root.append(keys, more, bar, reasons, into, line, said);
  stage.ui.prepend(host);

  let order: Node[] = [];
  let boxes: { box: Node; outer: boolean; button: HTMLButtonElement }[] = [];
  let drawn = '';
  let asked: { tree: Node | null; id: string; design: boolean; direct: boolean; wide: number; item?: string; folded: boolean; several: number } | undefined;
  let drag: { place: Place; x: number; y: number; on: boolean; drop: Drop | null; frame: number; dx: number; dy: number } | null = null;
  /** The box of entries that the pointer is in. */
  let over: Node | null = null;
  const touch = matchMedia('(pointer: coarse)');
  /** While somebody types, no tool stands beside the words. */
  let typing = false;
  /** Between the press on the page and its click nothing moves, or the click would land on a tool that came up. */
  let pressed = false;
  /** The text whose tools somebody asked for while writing in it. */
  let unfolded = '';
  /** A block that was moved with a key, to say where it is once it is there. */
  let moved = '';
  /** The block whose tools stand along the edge of the window. */
  let docked = '';
  /** Blocks that are chosen beside the one with the tools. */
  let also: string[] = [];
  /** The tools of Build that work on the page itself. They come when somebody builds. */
  let crafts: ReturnType<typeof import('./craft').craft> | null | undefined;

  const zoom = () => parseFloat(stage.ui.style.getPropertyValue('--z')) || 1;
  const rectOf = (id: string) => stage.find(id)?.getBoundingClientRect();
  const send = (act: Act) => stage.send(act);
  const say = (text: string) => {
    said.textContent = text;
  };

  function button(name: string, label: string, sign: keyof typeof ICONS, act: () => void, words = ''): HTMLButtonElement {
    const b = make('button', name, { type: 'button', 'aria-label': label, title: label });
    b.append(icon(sign));
    if (words) b.appendChild(make('span')).textContent = words;
    b.addEventListener('click', act);
    return b;
  }

  /** Bold, italic and a link, beside the words that are selected in a line. */
  const words = format(stage, (name, label, act) => button(name, label, name, act), zoom);
  root.append(words.bar);
  document.addEventListener('selectionchange', () => {
    const was = words.bar.hidden;
    words.paint(pressed);
    // One set of tools at a time.
    if (words.bar.hidden !== was) putBar();
  });

  /**
   * One look at the page, for as long as nothing on it moves. To find every block by itself, or to ask
   * for every tool again where the words are, takes far too long on a long page.
   */
  function look() {
    let blocks: Map<string, Element> | undefined;
    let texts: { el: Element; rect: DOMRect }[] | undefined;
    const find = (id: string) => {
      if (!blocks) {
        blocks = new Map([...stage.page.querySelectorAll('[data-node-id]')].map((el) => [el.getAttribute('data-node-id')!, el]));
        // In a list the selected block may be one of its copies.
        const { id: chosen } = stage.now();
        const el = chosen && stage.find(chosen);
        if (el) blocks.set(chosen, el);
      }
      return blocks.get(id);
    };
    /** What people read near `around`: the words themselves, and buttons as a whole. */
    const read = (around: Rect, rim = 6): Rect[] => {
      const far = 240 * zoom();
      const near = new DOMRect(around.left - far, around.top - far, around.right - around.left + 2 * far, around.bottom - around.top + 2 * far);
      texts ??= [
        ...order.map(({ id, kind, children }) => {
          // Of a text that folds out, the line that opens it always shows.
          if (kind === 'accordion') return find(id)?.querySelector(':scope > summary') ?? find(id);
          return !children.length && !/^(image|icon|divider|spacer|embed)$/.test(kind) && find(id);
        }),
        // The menu above the first section is read as well.
        ...stage.page.querySelectorAll('[data-region] a'),
      ].flatMap((el) => (el ? { el, rect: el.getBoundingClientRect() } : []));
      return texts.flatMap(({ el, rect }) => {
        // The answer to a question that is closed has a place, and is not there.
        if (!meet(near, rect) || !el.checkVisibility()) return [];
        const { left, top, right, bottom } = stage.framed(el);
        // The frame goes a little around the words.
        return [{ left: left + rim, top: top + rim, right: right - rim, bottom: bottom - rim }];
      });
    };
    return { find, read };
  }

  /** How much there is to read under a tool in this place. */
  const covers = ([x, y]: Spot, width: number, height: number, words: Rect[]) =>
    words.reduce((sum, each) => sum + Math.max(Math.min(x + width, each.right) - Math.max(x, each.left), 0) * Math.max(Math.min(y + height, each.bottom) - Math.max(y, each.top), 0), 0);

  /** The first of these places with nothing to read below it, or the one that covers the least. `whole`: all of it in the window. */
  function clear(spots: Spot[], width: number, height: number, words: Rect[], whole = true): Spot {
    const wide = document.documentElement.clientWidth;
    const under = (spot: Spot) =>
      spot[0] < 0 || spot[0] + width > wide || (whole && (spot[1] < 0 || spot[1] + height > innerHeight)) ? Infinity : covers(spot, width, height, words);
    let [best, least] = [spots[0], under(spots[0])];
    for (const spot of spots) {
      const now = least && under(spot);
      if (now < least) [best, least] = [spot, now];
    }
    return best;
  }

  /** What can be done with the selected block, drawn again only when that changes. */
  function fill(at: Place, design: boolean, folded: boolean): void {
    const { tree, direct, ai } = stage.now();
    const { id, kind } = at.node;
    const wide = innerWidth;
    const from = stage.from();
    // Asked with every step of the scrollbar.
    if (asked?.tree === tree && asked?.id === id && asked.design === design && asked.direct === direct && asked.wide === wide && asked.item === from?.item && asked.folded === folded && asked.several === also.length) return;
    asked = { tree, id, design, direct, wide, item: from?.item, folded, several: also.length };
    const up = shiftOp(tree!, id, 'up');
    const down = shiftOp(tree!, id, 'down');
    const cell = isCell(at);
    const row = cell ? wholeOf(tree!, at) : undefined;
    const again = mayRepeat(at);
    const away = mayRemove(at, design);
    const build = design && !direct;
    const here = rectOf(id);
    if (folded) {
      drawn = 'folded' + id;
      return bar.replaceChildren(button('tools', t('canvas.hands.tools_for', { kind: calledIn(at) }), 'tools', () => ((unfolded = id), paint())));
    }
    const beside = [-1, 1].some((step) => {
      const other = at.parent.children[at.index + step];
      const r = other && rectOf(other.id);
      return !!r && !!here && r.top < here.bottom && r.bottom > here.top && (r.left >= here.right || r.right <= here.left);
    });
    const entry = wordOf(at.parent);
    const word = entry || blockLabel(at.node);
    // In Edit nobody knows of boxes: a price has tools of its own, and every text in it leads to them.
    const whole = direct && !!entry;
    const around = row ?? (direct ? entryOf(tree!, at.parent.id) : undefined);
    // Words that stand in the block itself. Those of an entry are changed there.
    const writes = ai && !from && !at.node.binding && (kind === 'heading' || kind === 'text') && !!at.node.props.text;
    const key = JSON.stringify([id, kind, direct, around?.node.id, around && repeats(around.parent), !!up, !!down, again, away, beside, word, writes, cell && emptyOps(at).length, kind === 'image' && !!at.node.props.src, from, build, wide < 640 * zoom(), also.length]);
    if (key === drawn) return;
    drawn = key;
    const focused = bar.contains(root.activeElement) && root.activeElement!.className;
    bar.setAttribute('aria-label', t('canvas.hands.tools_for', { kind: calledIn(at) }));
    const name = make('span', 'says', { 'aria-hidden': 'true' });
    name.textContent = calledIn(at);
    const grip = button('grip', t('canvas.hands.move_by_dragging'), 'grip', () => {});
    grip.tabIndex = -1;
    grip.addEventListener('pointerdown', (e) => begin(e, grip));
    const menu = (name: string, label: string, sign: keyof typeof ICONS, part?: 'turn' | 'align') => {
      const b = button(name, label, sign, () => {
        const r = b.getBoundingClientRect();
        send({ what: 'menu', id, x: r.left, y: r.bottom, part });
      });
      b.setAttribute('aria-haspopup', 'menu');
      return b;
    };
    // Several at once have what is meant for all of them. The rest is in the menu.
    if (build && also.length) {
      name.textContent = t('canvas.hands.chosen', { count: also.length + 1 });
      bar.setAttribute('aria-label', t('canvas.hands.tools_for_the_chosen_blocks'));
      return bar.replaceChildren(
        name,
        button('twice', t('canvas.hands.duplicate'), 'twice', () => send({ what: 'key', keys: 'mod+d' })),
        button('remove', t('canvas.hands.remove'), 'remove', () => send({ what: 'remove', id })),
        menu('tools', t('canvas.hands.more_to_do_with_these'), 'tools'),
      );
    }
    const room = build && wide >= 640 * zoom();
    bar.replaceChildren(
      ...(around ? [button('whole', t('canvas.hands.whole', { word: wordOf(around.parent) }), 'whole', () => (stage.pick(around.node.id), keys.focus()), t('canvas.hands.whole', { word: wordOf(around.parent) }))] : []),
      ...(whole ? [name] : []),
      ...(from ? [button('open', t('canvas.hands.this_comes_from_each', { one: from.one.toLowerCase() }), 'open', () => send({ what: 'post', item: from.item }), t('canvas.hands.open_this', { one: from.one.toLowerCase() }))] : []),
      ...(kind === 'part' ? [button('open', t('canvas.hands.edit_the_shared_part'), 'open', () => send({ what: 'part', id }), t('canvas.hands.edit_the_shared_part'))] : []),
      ...(!cell && (up || down || design) ? [grip] : []),
      ...(kind === 'image'
        ? [button('picture', t('canvas.hands.change_picture'), 'picture', () => send({ what: 'picture', id }), at.node.props.src ? t('canvas.hands.change') : t('canvas.hands.choose'))]
        : []),
      ...(writes ? [button('ai', t('richtext.Toolbar.ai'), 'ai', () => send({ what: 'ai', id }))] : []),
      ...(up ? [button('up', beside ? t('canvas.hands.move_left') : t('canvas.hands.move_up'), beside ? 'left' : 'up', () => send({ what: 'up', id }))] : []),
      ...(down ? [button('down', beside ? t('canvas.hands.move_right') : t('canvas.hands.move_down'), beside ? 'right' : 'down', () => send({ what: 'down', id }))] : []),
      ...(whole
        ? [button('again', t('canvas.hands.add_another', { word }), 'add', () => send({ what: 'again', id })), button('copy', t('canvas.hands.copy_this', { word }), 'copy', () => send({ what: 'copy', id }))]
        : cell ? [button('again', t('canvas.hands.add_another', { word: wordOf(row!.parent) }), 'add', () => send({ what: 'again', id }))]
        : [button('add', t('canvas.hands.add_something_below'), 'add', () => send({ what: 'add', id })), ...(again ? [button('again', t('canvas.hands.add_another', { word }), 'copy', () => send({ what: 'again', id }))] : [])]),
      ...(room && /^(heading|text|button|link)$/.test(kind) && !at.node.binding ? [menu('turn', t('canvas.hands.turn_it_into'), 'turn', 'turn')] : []),
      ...(room && (/^(heading|text)$/.test(kind) || blockOf(kind)?.box) ? [menu('align', t('canvas.hands.where_the_text_stands'), 'align', 'align')] : []),
      ...(build && !again && !cell ? [button('twice', t('canvas.hands.duplicate'), 'twice', () => send({ what: 'key', keys: 'mod+d' }))] : []),
      ...(cell && !emptyOps(at).length ? [] : [button('remove', cell ? t('canvas.hands.empty_this_cell') : whole ? t('canvas.hands.remove_this', { word }) : t('canvas.hands.remove'), 'remove', () => (away ? send({ what: 'remove', id }) : refuse()))]),
      ...(build ? [menu('tools', t('canvas.hands.more_to_do_with_this'), 'tools')] : []),
    );
    if (!away) bar.querySelector('.remove')?.setAttribute('aria-disabled', 'true');
    if (focused) (bar.querySelector<HTMLElement>('.' + focused) ?? bar.querySelector<HTMLElement>('button:not([tabindex])'))?.focus();
  }

  /** Why this cannot be taken away, for the eyes and the ears. */
  function refuse(): void {
    reasons.textContent = t('canvas.hands.this_belongs_to_the_design');
    reasons.hidden = false;
    say(reasons.textContent);
    putBar();
  }

  function putBar({ read } = look()): void {
    if (pressed) return;
    const { tree, id, writing, editable, design, direct } = stage.now();
    typing &&= writing === 'line';
    if (id !== unfolded || !writing) unfolded = '';
    const at = tree && editable && writing !== 'text' && !typing && words.bar.hidden && !drag?.on && id ? placeOf(tree, id) : undefined;
    const el = at && stage.find(at.node.id);
    bar.hidden = !el;
    if (!at || !el) return void (reasons.hidden = true);
    if (asked?.id !== id) reasons.hidden = true;
    // Whoever writes sees the words. One small button beside them has the tools.
    const folded = direct && writing === 'line' && !unfolded;
    bar.classList.toggle('folded', folded);
    bar.classList.remove('narrow', 'docked');
    bar.style.width = '';
    fill(at, design, folded);
    const z = zoom();
    const r = stage.framed(el);
    let width = bar.offsetWidth * z;
    const height = bar.offsetHeight * z;
    const wide = document.documentElement.clientWidth;
    let x: number;
    let y: number;
    if (folded) {
      x = r.right + 6 * z;
      y = Math.max(r.top + (Math.min(r.height, 60 * z) - height) / 2, 4 * z);
      const left = Math.max(r.right - width, 4 * z);
      [x, y] = clear([[x, y], [left, r.top - height - 4 * z], [left, r.bottom + 4 * z], [r.left - width - 6 * z, y]], width, height, read(r));
    } else {
      const label = direct ? 0 : (document.getElementById('sel-bar')?.getBoundingClientRect().width ?? 0) + 8 * z;
      // On one line with the name of the block, or above it when that leaves too little room.
      x = Math.max(r.right - width, r.left + label);
      y = r.top - height - 4 * z;
      if (x + width > wide - 4 * z) x = Math.max(wide - width - 4 * z, 4 * z);
      if (x < r.left + label) y -= 18 * z;
      // At the end of a line with a short text, so that the one above it can be read.
      const around = el.parentElement!.getBoundingClientRect().right;
      const middle = r.top + r.height / 2;
      const line = [...el.parentElement!.children].filter((each) => each !== el).map((each) => stage.framed(each as HTMLElement)).filter((each) => each.width && each.top < middle && each.bottom > middle);
      const end = Math.max(r.right, ...line.map((each) => each.right)) + 6 * z;
      const room = Math.min(around, wide) - end;
      if (direct && !el.firstElementChild && el.textContent) {
        // Without its words the way to the whole entry may leave room enough.
        const words = (bar.querySelector<HTMLElement>('.whole > span')?.offsetWidth ?? 0) * z;
        if (words && width > room && width - words <= room) bar.classList.add('narrow'), (width -= words);
        if (width <= room) [x, y] = [end, Math.max(middle - height / 2, 4 * z)];
      }
      if (direct || at.parent === tree) {
        // What is on the page stays readable, the block itself where it can.
        const [left, above, under] = [Math.max(r.left, 4 * z), r.top - height - 4 * z, r.bottom + 4 * z];
        const whole = repeats(at.parent) || at.node.kind === 'image' || at.parent === tree ? [r.top + 4 * z, r.bottom - height - 4 * z] : [];
        // Between two lines of a card there is no room. Below the card there is, or below a list that is not long.
        const card = entryOf(tree!, at.node.id);
        const rims = card ? [rectOf(card.node.id), rectOf(card.parent.id)].filter((rim, i) => !!rim && (!i || rim.height < 240 * z)) : [];
        const tops = [y, above, under, ...whole, ...rims.flatMap((rim) => [rim!.bottom + 4 * z, rim!.top - height - 4 * z])];
        const spots = tops.flatMap((top): Spot[] => (direct ? [[x, top], [left, top]] : [[x, top]]));
        [x, y] = clear([...spots, [end, Math.max(middle - height / 2, 4 * z)], [r.left - width - 6 * z, middle - height / 2]], width, height, read({ ...edges(r), top: Math.min(r.top, ...tops), bottom: Math.max(r.bottom, ...tops) }));
      }
    }
    if (y < 4 * z) y = r.bottom + height + 8 * z < innerHeight ? r.bottom + 4 * z : Math.min(Math.max(r.top + 4 * z, 4 * z), innerHeight - height - 4 * z);
    const out = r.bottom < 0 || r.top > innerHeight ? 'hidden' : '';
    // On a phone there may be no free place at all. Then the tools stand along the edge of the window, and the page ends above them.
    const dock = wide < 640 * z && !out && covers([x, y], width, height, read({ left: x, top: y, right: x + width, bottom: y + height }, 0)) > 0;
    bar.classList.toggle('docked', dock);
    if (dock) {
      bar.style.width = wide / z + 'px';
      [x, y] = [0, innerHeight - bar.offsetHeight * z];
      if (docked !== id && r.bottom > y && r.top > 8 * z) scrollBy(0, Math.min(r.bottom - y + 8 * z, r.top - 8 * z));
      docked = id!;
    } else docked = '';
    document.body.style.paddingBottom = dock ? bar.offsetHeight * z + 'px' : '';
    for (const [each, top] of [[bar, y], [reasons, y + height + 4 * z]] as const) {
      each.style.transform = `translate(${x}px,${top}px) scale(${z})`;
      each.style.visibility = out;
    }
  }

  /** Where the next thing begins below a box. The space above the words of the next section is free as well. */
  function below(el: Element): number {
    if (el.nextElementSibling) return el.nextElementSibling.getBoundingClientRect().top;
    const around = el.parentElement!;
    const next = around.nextElementSibling;
    const room = next && stage.page.contains(next) ? parseFloat(getComputedStyle(next).paddingTop) || 0 : 0;
    return around.getBoundingClientRect().bottom + room;
  }

  /** The nearest box of entries around a block. */
  const boxOf = (id: string | null) => boxes.filter(({ box }) => id && (box.id === id || placeOf(box, id))).at(-1);

  /**
   * One more of what repeats, below its last entry: while the pointer or the cursor is there. Without
   * a pointer nobody can look for it, so it stands wherever nothing else does.
   */
  function putMore({ find, read } = look()): void {
    const z = zoom();
    const wanted = [boxOf(stage.now().id), boxes.find(({ box }) => box === over), ...(touch.matches ? boxes.filter(({ outer }) => outer) : [])];
    // What lies there already. Two buttons in one place would hide each other.
    const taken: DOMRect[] = [bar, document.getElementById('plug')].filter((el): el is HTMLElement => !!el && getComputedStyle(el).visibility !== 'hidden').map((el) => el.getBoundingClientRect()).filter(({ width }) => width);
    for (const each of new Set([...wanted.slice(0, 2), ...wanted, ...boxes])) {
      if (!each) continue;
      const b = each.button;
      const at = wanted.indexOf(each);
      const el = at >= 0 && !drag?.on ? find(each.box.id) : null;
      const r = el?.getBoundingClientRect();
      b.hidden = !r?.width || r.bottom < 0 || r.top > innerHeight;
      if (b.hidden) continue;
      const height = b.offsetHeight * z;
      const free = below(el!) - r!.bottom - height;
      // Rather over the edge of the last entry than over what follows.
      const gap = each.outer ? Math.min(GAP * z, Math.max(free - 4 * z, -height / 2)) : free >= 0 ? Math.min(GAP * z, free / 2) : -8 * z;
      const [wide, last] = [b.offsetWidth * z, find(each.box.children.at(-1)!.id)];
      const [centre, end] = [r!.left + (r!.width - wide) / 2, last && stage.framed(last)];
      const [x, y] = clear([
        [centre, r!.bottom + gap], [r!.left, r!.bottom + gap], [r!.right - wide, r!.bottom + gap],
        ...(end ? [[end.right + 6 * z, (end.top + end.bottom - height) / 2], [end.right + 6 * z, end.bottom - height]] as Spot[] : []),
        ...taken.map(({ right, top }): Spot => [right + 6 * z, top]),
        // A picture or a map below it gives room before words do.
        [centre, r!.bottom + 4 * z],
      ], wide, height, [...read(r!), ...taken], false);
      b.style.transform = `translate(${x}px,${y}px) scale(${z})`;
      const own = b.getBoundingClientRect();
      b.hidden = (at > 1 && free < GAP * z) || taken.some((other) => meet(own, other))
        // On a phone it gives way. The bar of an entry has the same button.
        // While somebody writes, so does the bar below the page.
        || (innerWidth < 640 * z && !!stage.now().writing && each === wanted[0])
        || (innerWidth < 640 * z && covers([own.left, own.top], own.width, own.height, read(r!)) > 0);
      if (!b.hidden) taken.push(own);
    }
  }

  /** The innermost box of entries at a point, with the way to its button. */
  function boxAt(x: number, y: number): Node | null {
    const z = zoom();
    const { find } = look();
    const found = boxes.filter(({ box, button: b }) => {
      const r = find(box.id)?.getBoundingClientRect();
      const to = box === over && !b.hidden ? b.getBoundingClientRect() : r;
      return r && to && x >= Math.min(r.left, to.left) && x <= Math.max(r.right, to.right) && y >= Math.min(r.top, to.top) && y <= Math.max(r.bottom, to.bottom + (to === r ? 0 : 8 * z));
    });
    return found.at(-1)?.box ?? null;
  }

  // --- moving with the pointer ----------------------------------------------

  function begin(e: PointerEvent, grip: HTMLElement): void {
    const { tree, id } = stage.now();
    const place = tree && placeOf(tree, id);
    if (e.button || !place) return;
    e.preventDefault();
    grip.setPointerCapture(e.pointerId);
    drag = { place, x: e.clientX, y: e.clientY, on: false, drop: null, frame: 0, dx: e.clientX, dy: e.clientY };
    grip.addEventListener('pointermove', along);
    grip.addEventListener('pointerup', () => finish(true), { once: true });
    grip.addEventListener('pointercancel', () => finish(false), { once: true });
  }

  function along(e: PointerEvent): void {
    if (!drag) return;
    [drag.dx, drag.dy] = [e.clientX, e.clientY];
    if (!drag.on) {
      if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 5 * zoom()) return;
      drag.on = true;
      say(t('canvas.hands.moving', { kind: blockLabel(drag.place.node) }));
      paint();
    }
    drag.frame ||= requestAnimationFrame(step);
  }

  function step(): void {
    if (!drag?.on) return;
    drag.frame = 0;
    const edge = EDGE * zoom();
    const by = drag.dy < edge ? drag.dy - edge : drag.dy > innerHeight - edge ? drag.dy - innerHeight + edge : 0;
    const was = scrollY;
    if (by) scrollBy(0, by / 4);
    drag.drop = target(drag.place, drag.dx, drag.dy);
    show(drag.drop);
    if (scrollY !== was) drag.frame = requestAnimationFrame(step);
  }

  /** Where it would go. Without the permission to change the design it stays in its box. */
  function target(place: Place, x: number, y: number): Drop | null {
    const { tree, design } = stage.now();
    if (!tree) return null;
    let box = place.parent;
    if (design && place.node.kind !== 'section') {
      const hit = stage.at(document.elementFromPoint(x, y));
      const found = hit && hit !== place.node.id && !placeOf(place.node, hit) ? placeOf(tree, hit) : undefined;
      if (found) {
        const chain = [...found.around, found.node];
        const r = rectOf(found.node.id);
        const rim = 10 * zoom();
        // Close to the edge of a box means beside the box.
        if (r && fits(found.node, found.around, place.node) && (y < r.top + rim || y > r.bottom - rim) && !!found.parent.children.length) chain.pop();
        // A card over another card of its row takes a place beside it, not in it.
        const beside = chain.findIndex((each) => each.kind === place.node.kind && each.children.length > 0 && place.parent.children.includes(each));
        if (beside > 0) chain.length = beside;
        while (chain.length > 1 && !fits(chain.at(-1)!, chain.slice(0, -1), place.node)) chain.pop();
        box = chain.at(-1)!;
      }
    }
    const shown = box.children.map((child) => ({ child, el: stage.find(child.id) })).filter((each) => each.el);
    if (!shown.length || (shown.length === 1 && shown[0].child === place.node)) {
      const r = box !== place.parent && rectOf(box.id);
      return r ? { parent: box.id, index: 0, line: { x: r.left + 8, y: (r.top + r.bottom) / 2 - 1.5, width: r.width - 16, height: 3 } } : null;
    }
    const gap = gapAt(shown.map(({ el }) => stage.box(el!)), x, y);
    if (!gap) return null;
    const before = shown[gap.index]?.child;
    const to = before ? box.children.indexOf(before) : box.children.indexOf(shown.at(-1)!.child) + 1;
    const same = box === place.parent;
    const index = same && to > place.index ? to - 1 : to;
    return same && index === place.index ? null : { parent: box.id, index, line: gap.line };
  }

  function show(drop: Drop | null): void {
    line.hidden = into.hidden = !drop;
    if (!drop) return;
    const { x, y, width, height } = drop.line;
    Object.assign(line.style, { transform: `translate(${x}px,${y}px)`, width: width + 'px', height: height + 'px' });
    const r = rectOf(drop.parent);
    into.hidden = !r;
    if (r) Object.assign(into.style, { left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' });
  }

  function finish(done: boolean): void {
    const last = drag;
    if (!last) return;
    cancelAnimationFrame(last.frame);
    bar.querySelector('.grip')?.removeEventListener('pointermove', along as EventListener);
    const drop = last.on && done ? target(last.place, last.dx, last.dy) : null;
    drag = null;
    show(null);
    if (drop) send({ what: 'move', id: last.place.node.id, parent: drop.parent, index: drop.index });
    if (last.on) say(drop ? t('canvas.hands.moved') : t('canvas.hands.stays_where_it_was'));
    paint();
  }

  // --- the keyboard ---------------------------------------------------------

  function tell(node: Node): void {
    const { tree } = stage.now();
    const at = tree && placeOf(tree, node.id);
    if (!at) return;
    const first = repeats(at.parent) ? firstWords(node) : undefined;
    const words = extraText(node) || (first && extraText(first));
    const name = calledIn(at) + (words ? `, “${words}”` : '');
    say(t('canvas.hands.which_of', { name, place: at.index + 1, count: at.parent.children.length }));
  }

  function go(node: Node | undefined): void {
    if (!node) return;
    stage.pick(node.id);
    tell(node);
  }

  function open(node: Node): void {
    if (node.kind === 'image') send({ what: 'picture', id: node.id });
    else if (/^(heading|text|button|link)$/.test(node.kind) && !node.binding) stage.write(node.id);
    else if (node.kind === 'part') send({ what: 'part', id: node.id });
    else go(node.children[0]);
  }

  const own = (e: Event) => {
    const at = e.composedPath()[0];
    return at === keys || !host.contains(e.target as globalThis.Node | null);
  };

  addEventListener('keydown', (e) => {
    if (drag && e.key === 'Escape') {
      e.preventDefault();
      return finish(false);
    }
    const { tree, id, writing, editable, design } = stage.now();
    if (e.defaultPrevented || e.isComposing || !tree || !editable) return;
    const forward = (keys: string) => (e.preventDefault(), send({ what: 'key', keys }));
    if (writing) {
      if (ours(e, 'field', false) === 'mod+s') return forward('mod+s');
      if (writing === 'line' && (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'k') return e.preventDefault(), void link(stage);
      const beside = e.key === 'Tab' && !e.altKey && !e.metaKey && !e.ctrlKey && id ? cellBeside(tree, id, e.shiftKey ? -1 : 1) : null;
      if (beside?.cell) return e.preventDefault(), stage.write(beside.cell.id);
      if (beside?.row) return e.preventDefault(), send({ what: 'again', id: beside.row.id });
      const el = id && stage.find(id);
      // In a text that says nothing yet, "/" asks what else could stand there.
      if (e.key === '/' && el && el.contains(e.target as globalThis.Node) && !el.textContent?.trim()) e.preventDefault(), send({ what: 'add', id, instead: true, search: true });
      return;
    }
    const build = design && !stage.now().direct;
    const known = ours(e, 'page', build);
    if (known) return forward(known);
    if (!own(e)) {
      // From the bar back to the block.
      if (e.key === 'Escape') e.preventDefault(), keys.focus();
      const buttons = [...bar.querySelectorAll<HTMLElement>('button:not(.grip)')];
      const at = buttons.indexOf(root.activeElement as HTMLElement);
      const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
      if (step && at >= 0) e.preventDefault(), buttons[(at + step + buttons.length) % buttons.length].focus();
      return;
    }
    const at = placeOf(tree, id);
    const mod = e.metaKey || e.ctrlKey;
    const key = e.key.toLowerCase();
    if (build && mod && !e.altKey && !e.shiftKey && key === 'd') return forward('mod+d');
    const done = (act: () => void) => (e.preventDefault(), act());
    if (mod && !e.altKey && !e.shiftKey && key === 'd') {
      const entry = at && (mayRepeat(at) ? at : entryOf(tree, at.node.id));
      return done(() => (entry ? send({ what: 'again', id: entry.node.id }) : say(t('canvas.hands.nothing_like_it'))));
    }
    if (mod || !at) {
      if (!mod && !at && (key === 'arrowdown' || key === 'enter') && root.activeElement === keys) done(() => go(order[0]));
      return;
    }
    const { node } = at;
    if (e.altKey && (key === 'arrowup' || key === 'arrowdown')) {
      const dir = key === 'arrowup' ? 'up' : 'down';
      const { id } = wholeOf(tree, at).node;
      return done(() => (shiftOp(tree, id, dir) ? ((moved = node.id), send({ what: dir, id })) : say(t('canvas.hands.it_is_at_the_end'))));
    }
    if (e.altKey || e.shiftKey) return;
    const now = order.indexOf(node);
    if (key === 'arrowdown') done(() => go(order[now + 1]));
    else if (key === 'arrowup') done(() => go(order[now - 1]));
    else if (key === 'enter') done(() => open(node));
    else if (key === 'escape') done(() => at.around.length > 1 && go(at.parent));
    else if (key === 'delete' || key === 'backspace') {
      done(() => (mayRemove(at, design) || also.length ? send({ what: 'remove', id: node.id }) : refuse()));
    } else if (key === 'tab' && root.activeElement === keys) {
      // The tools cannot be reached while their block is out of view. Then Tab goes on as it does anywhere.
      bar.querySelector<HTMLElement>('button:not(.grip)')?.focus();
      if (root.activeElement !== keys) e.preventDefault();
    }
  });
  keys.addEventListener('focus', () => {
    const { tree, id } = stage.now();
    const at = tree && placeOf(tree, id);
    if (at) tell(at.node);
    else go(order[0]);
  });
  // The text that is being written keeps the cursor when a button next to it is pressed.
  root.addEventListener('pointerdown', (e) => {
    if ((e.target as Element).closest('button')) e.preventDefault();
  });
  // A tool that came up under the pointer is not meant by the second click of a double one.
  let onPage = false;
  stage.page.addEventListener('click', () => void (onPage = true), true);
  root.addEventListener('click', (e) => {
    if (onPage && (e as MouseEvent).detail > 1) return e.stopPropagation();
    onPage = false;
  }, true);

  // --- the clipboard, and files ---------------------------------------------

  /** No text is selected or being written, so it is about the block. */
  const block = () => {
    const { tree, id, writing, editable } = stage.now();
    const free = editable && !writing && (getSelection()?.isCollapsed ?? true);
    return { free, id, node: free && tree ? placeOf(tree, id)?.node : undefined };
  };
  /** All that are chosen, from top to bottom. */
  const chosen = (): Node[] => {
    const { tree, id } = stage.now();
    const all = [id, ...also];
    const walk = (at: Node): Node[] => at.children.flatMap((node) => (all.includes(node.id) ? [node] : node.kind === 'part' ? [] : walk(node)));
    return tree ? walk(tree) : [];
  };
  function copy(e: ClipboardEvent): void {
    const { node } = block();
    if (!node || !e.clipboardData) return;
    e.preventDefault();
    const { html, text } = clipOf(chosen());
    e.clipboardData.setData('text/html', html);
    e.clipboardData.setData('text/plain', text);
    // The menu can paste it as well, and may not read the clipboard.
    send({ what: 'copied', html });
    if (e.type === 'cut') send({ what: 'cut', id: node.id });
    else say(t('canvas.hands.copied'));
  }
  addEventListener('copy', copy);
  addEventListener('cut', copy);
  addEventListener('paste', (e) => {
    const { free, id } = block();
    if (!free || e.defaultPrevented) return;
    const files = [...(e.clipboardData?.files ?? [])];
    const html = e.clipboardData?.getData('text/html') ?? '';
    if (html.includes(MARK)) e.preventDefault(), send({ what: 'paste', id, html });
    else if (files.length) e.preventDefault(), send({ what: 'files', id, files });
  });

  const brings = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files') && !!stage.now().editable && !(stage.now().writing === 'text' && stage.at(e.target) === stage.now().id);
  addEventListener('dragover', (e) => {
    if (e.defaultPrevented || !brings(e)) return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'copy';
    const id = stage.at(e.target);
    const el = id && stage.find(id);
    if (!el) return show(null);
    const r = stage.box(el);
    const { tree } = stage.now();
    const onto = placeOf(tree!, id)?.node.kind === 'image';
    line.hidden = onto;
    into.hidden = !onto;
    Object.assign(into.style, { left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' });
    Object.assign(line.style, { transform: `translate(${r.left}px,${r.bottom + 2}px)`, width: r.width + 'px', height: '3px' });
  });
  addEventListener('dragleave', (e) => {
    if (!e.relatedTarget) show(null);
  });
  addEventListener('drop', (e) => {
    show(null);
    if (e.defaultPrevented || !brings(e)) return;
    e.preventDefault();
    send({ what: 'files', id: stage.at(e.target), files: [...e.dataTransfer!.files] });
  });

  addEventListener('message', ({ source, data }: MessageEvent) => {
    if (source === parent && data?.type === 'gesso:also') {
      also = data.ids ?? [];
      putBar();
    }
    if (source !== parent || data?.type !== 'gesso:where' || typeof data.id !== 'string') return;
    const el = stage.find(data.id);
    const r = el && stage.box(el);
    if (r) send({ what: 'at', id: data.id, x: r.left, y: r.top, width: r.width, height: r.height });
  });

  stage.page.addEventListener('input', () => {
    if (typing || stage.now().writing !== 'line') return;
    typing = true;
    putBar();
  });
  const release = () => setTimeout(() => pressed && ((pressed = false), paint()));
  stage.page.addEventListener('mousedown', () => void (pressed = true), true);
  for (const name of ['mouseup', 'dragend', 'blur']) addEventListener(name, release);
  stage.page.addEventListener('mousemove', (e) => {
    if (!e.buttons && pressed) release();
    if (typing) typing = false, putBar();
    const at = boxAt(e.clientX, e.clientY);
    if (at === over) return;
    over = at;
    putMore();
  });

  function paint(): void {
    words.paint(pressed);
    const seen = look();
    const place = () => scrollY + document.body.style.paddingBottom;
    const was = place();
    putBar(seen);
    // Tools along the edge of the window may have moved the page.
    putMore(place() === was ? seen : look());
    crafts?.paint();
  }

  /** Only for somebody who builds. In Edit nothing of it is loaded. */
  function bringCraft(): void {
    const { design, direct, editable } = stage.now();
    if (crafts !== undefined || !design || direct || !editable) return;
    crafts = null;
    const url = './craft.js';
    (import.meta.env.DEV ? import('./craft') : import(/* @vite-ignore */ url)).then(
      (m: typeof import('./craft')) => {
        crafts = m.craft(stage, root, say);
        crafts.paint();
      },
      () => (crafts = undefined),
    );
  }

  return {
    changed() {
      const { tree, editable } = stage.now();
      order = tree && editable ? inOrder(tree) : [];
      const found = tree && editable ? repeating(tree) : [];
      if (JSON.stringify(found.map(({ box, outer }) => [box.id, repeats(box), outer])) !== JSON.stringify(boxes.map(({ box, outer }) => [box.id, repeats(box), outer]))) {
        boxes = found.map(({ box, outer }) => {
          const label = t('canvas.hands.add_another', { word: wordOf(box) });
          const b = make('button', 'another', { type: 'button' });
          b.append(icon('add'), label);
          b.addEventListener('click', () => {
            const last = boxes.find((each) => each.button === b)?.box.children.at(-1);
            if (last) send({ what: 'again', id: last.id });
          });
          return { box, outer, button: b };
        });
        more.replaceChildren(...boxes.map((each) => each.button));
      } else boxes.forEach((each, i) => (each.box = found[i].box));
      if (over) over = boxes.find(({ box }) => box.id === over!.id)?.box ?? null;
      keys.tabIndex = editable ? 0 : -1;
      const at = moved && order.find(({ id }) => id === moved);
      if (at) (moved = ''), tell(at);
      bringCraft();
      crafts?.changed();
    },
    paint,
    focus: () => keys.focus(),
  };
}

(globalThis as { gessoHands?: typeof hands }).gessoHands = hands;
