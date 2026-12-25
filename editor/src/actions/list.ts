/**
 * Everything that can be done with a page and its blocks, once. The menu of a block, the command
 * palette, the list of keys and the keyboard itself read it from here.
 */
import type { VNode } from 'preact';
import { messageOf } from '../api/message';
import { blockName, blockOf } from '../blocks/registry';
import { building, switchMode } from '../pages/mode';
import { atDevice } from '../panels/design/breakpoints';
import { calledIn, firstWords, isCell, isRow, mayRemove, mayRepeat, placeOf, type Place } from '../layers/acts';
import { wordOf } from '../layers/called';
import { DEVICES } from '../state/device';
import { can } from '../state/role';
import { shownNode } from '../state/store';
import type { GessoHost, Node, NodeId, Patch } from '../state';
import { bareOps, chosen, copyOps, mayTurn, mayUnwrap, mayWrap, reachOut, readWorn, removeOps, shiftOps, turnedNow, turnOps, unwrapOps, wearAll, wornBy, wrapOps, type Turned } from './ops';
import { lead, makePart } from './dialogs';
import { t } from '../words';

/** What is on the page and chosen now. */
export interface Now {
  host: GessoHost;
  root: Node;
  /** The chosen blocks, from top to bottom. */
  places: Place[];
  /** The one that was chosen first. */
  one?: Place;
  /** Whether somebody builds: the design may change, and its tools are open. */
  build: boolean;
  /** The part of the canvas. */
  tools: Tools;
}

/** What the actions need besides the page. */
export interface Tools {
  /** For whoever does not see it happen on the page. */
  say(text: string): void;
  /** What the page does not show by itself. With `back`, Undo is beside it and chooses that block. */
  tell(text: string, back?: NodeId): void;
  /** The keyboard goes to the page again. */
  focus(): void;
  open(what: 'palette' | 'keys'): void;
  /** Put the chosen blocks on the clipboard. */
  copy(cut: boolean): void;
  /** What was copied last in this browser. */
  copied(): string | null;
  twin(node: Node): Node;
  /** The menu of a block, beside it. */
  menu(id: NodeId): void;
  /** Something over the page, one thing at a time. */
  show(view: VNode): void;
  close(): void;
}

export type Group = 'block' | 'add' | 'arrange' | 'look' | 'select' | 'view' | 'page';
export const GROUPS: Record<Group, string> = {
  block: t('actions.list.this_block'), add: t('actions.list.add'), arrange: t('actions.list.arrange'), look: t('actions.list.look'), select: t('actions.list.select'), view: t('actions.list.view'), page: t('actions.list.page'),
};

export interface Action {
  id: string;
  group: Group;
  name: string | ((now: Now) => string);
  /** Other words that somebody may type for it. */
  words?: string;
  /** The first is shown. */
  keys?: string[];
  /** Whether it can be done now. */
  when?(now: Now): boolean;
  run(now: Now): void;
  /** Also in the menu of a block. */
  menu?: boolean;
  /** Only while somebody builds, who may change the design. */
  build?: boolean;
  /** `turn` and `align` have a button of their own at the block. */
  part?: 'turn' | 'align';
  /** It is on already. */
  on?(now: Now): boolean;
}

const WORN = 'gesso:worn';
const ZOOMS = [0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4];

export function nowOf(host: GessoHost, tools: Tools): Now | undefined {
  const { page, selection, also = [] } = host.store.getState();
  if (!page) return;
  const root = page.root;
  return { host, root, places: chosen(root, [selection, ...also]), one: placeOf(root, selection), build: can('design') && building(), tools };
}

const many = ({ places }: Now) => places.length;
const single = (now: Now) => now.places.length === 1;
const writes = () => can('edit');
const design = (now: Now) => now.build && writes();
const wears = ({ one }: Now) => !!one && one.node.kind !== 'part';

/** Do it in one step, and choose what comes of it. */
function apply({ host }: Now, patch: Patch, select?: NodeId | null, also?: NodeId[]): void {
  if (!patch.length) return;
  host.store.apply(patch);
  if (select !== undefined) host.store.select(select);
  if (also?.length) host.store.set({ also });
}
const count = (n: number) => t('actions.list.blocks', { count: n });
const naming = (now: Now) => (now.places.length > 1 ? count(now.places.length) : calledIn(now.places[0]!));

const stored = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};

/** How large the page is shown, one step more or less than now. */
export function zoomBy(host: GessoHost, dir: 1 | -1): number {
  const { zoom, scale = 1 } = host.store.getState();
  const now = zoom ?? scale;
  const next = dir > 0 ? ZOOMS.find((z) => z > now + 0.01) ?? 4 : ZOOMS.filter((z) => z < now - 0.01).at(-1) ?? 0.25;
  host.store.set({ zoom: next });
  return next;
}
const percent = (n: number) => t('actions.list.text', { percent: Math.round(n * 100) });

/** The buttons at the top of the window and in its menu do the rest. */
const click = (selector: string) => document.querySelector<HTMLElement>(selector)?.click();

const TURNS: [Turned, string][] = [
  ['heading1', t('actions.list.heading_1')], ['heading2', t('actions.list.heading_2')], ['heading3', t('actions.list.heading_3')], ['text', blockName('text')], ['button', blockName('button')], ['link', blockName('link')],
];
const SIDES = [['left', t('actions.list.align_left')], ['center', t('actions.list.align_in_the_middle')], ['right', t('actions.list.align_right')]] as const;
const aligns = ({ one }: Now) => !!one && (['heading', 'text'].includes(one.node.kind) || !!blockOf(one.node.kind)?.box);

export const ACTIONS: Action[] = [
  // --- this block
  { id: 'write', group: 'block', name: ({ one }) => (one?.node.kind === 'image' ? t('actions.list.change_the_picture') : one?.node.kind === 'part' ? t('actions.list.edit_the_shared_part') : t('actions.list.write_in_it')), keys: ['enter'], menu: true,
    when: (now) => writes() && single(now) && (['image', 'part'].includes(now.one!.node.kind) || (firstWords(now.one!.node) === now.one!.node)),
    run: ({ host, one }) => one!.node.kind === 'image' ? host.act?.({ what: 'picture', id: one!.node.id }) : one!.node.kind === 'part' ? host.act?.({ what: 'part', id: one!.node.id }) : host.write?.(one!.node.id) },
  { id: 'describe', group: 'block', name: t('actions.list.describe_the_picture'), words: t('actions.list.alt_text'), when: (now) => writes() && now.one?.node.kind === 'image', run: ({ host, one }) => host.act?.({ what: 'describe', id: one!.node.id }) },
  { id: 'link', group: 'block', name: t('actions.list.change_where_it_leads'), words: t('actions.list.link_address_href'), menu: true,
    build: true, when: (now) => single(now) && 'href' in (blockOf(now.one!.node.kind)?.props ?? {}),
    run: ({ host, tools, one }) => lead(host, tools, one!.node.id) },
  { id: 'copy', group: 'block', name: t('actions.list.copy'), keys: ['mod+c'], menu: true, when: (now) => many(now) > 0, run: ({ tools }) => tools.copy(false) },
  { id: 'cut', group: 'block', name: t('actions.list.cut'), keys: ['mod+x'], menu: true, when: (now) => writes() && many(now) > 0 && (now.build || mayRemove(now.one!, can('design'))), run: ({ tools }) => tools.copy(true) },
  { id: 'paste', group: 'block', name: t('actions.list.paste_the_copied_block'), keys: ['mod+v'], menu: true, when: ({ tools }) => writes() && !!tools.copied(),
    run: ({ host, tools, one }) => host.act?.({ what: 'paste', id: one?.node.id ?? null, html: tools.copied()! }) },
  { id: 'again', group: 'block', name: ({ one }) => t('actions.list.add_another', { word: (one && wordOf(one.parent)) || blockName(one?.node.kind ?? '').toLowerCase() }), menu: true,
    when: (now) => writes() && single(now) && mayRepeat(now.one!), run: ({ host, one }) => host.act?.({ what: 'again', id: one!.node.id }) },
  { id: 'duplicate', group: 'block', name: t('actions.list.duplicate'), words: t('actions.list.copy_again'), keys: ['mod+d'], menu: true, build: true, when: (now) => many(now) > 0 && !now.places.some(isCell),
    run: (now) => {
      const { patch, made } = copyOps(now.places, now.tools.twin);
      apply(now, patch, made[0], made.slice(1));
      now.tools.tell(t('actions.list.duplicated', { what: naming(now) }), now.places[0]!.node.id);
    } },
  { id: 'remove', group: 'block', name: t('actions.list.remove'), words: t('actions.list.delete'), keys: ['delete', 'backspace'], menu: true, when: (now) => writes() && many(now) > 0,
    run: (now) => {
      if (now.places.length === 1 || !now.build) return now.host.act?.({ what: 'remove', id: now.one!.node.id });
      const { patch, next } = removeOps(now.places);
      apply(now, patch, next);
      now.tools.tell(t('actions.list.removed', { what: naming(now) }), now.places[0]!.node.id);
    } },

  { id: 'menu', group: 'block', name: t('actions.list.open_its_menu'), keys: ['shift+f10', 'contextmenu'], build: true, when: (now) => many(now) > 0, run: ({ tools, places }) => tools.menu(places[0]!.node.id) },

  // --- add
  { id: 'add', group: 'add', name: t('actions.list.add_something_below'), words: t('actions.list.insert_new_block'), keys: ['/'], menu: true, when: writes, run: ({ host, one }) => host.act?.({ what: 'add', id: one?.node.id ?? null, search: true }) },
  { id: 'above', group: 'add', name: t('actions.list.add_something_above'), words: t('actions.list.insert_new_block'), menu: true, build: true, when: (now) => single(now), run: ({ host, one }) => host.act?.({ what: 'add', id: one!.node.id, above: true, search: true }) },
  { id: 'section', group: 'add', name: t('actions.list.add_a_section'), words: t('actions.list.ready_made_insert'), when: writes, run: ({ host, one }) => host.act?.({ what: 'section', id: one?.node.id ?? null }) },

  // --- arrange
  { id: 'up', group: 'arrange', name: t('actions.list.move_up'), words: t('actions.list.before_earlier_left'), keys: ['alt+arrowup'], menu: true, when: (now) => writes() && shiftOps(now.places, 'up').length > 0, run: (now) => shift(now, 'up') },
  { id: 'down', group: 'arrange', name: t('actions.list.move_down'), words: t('actions.list.after_later_right'), keys: ['alt+arrowdown'], menu: true, when: (now) => writes() && shiftOps(now.places, 'down').length > 0, run: (now) => shift(now, 'down') },
  { id: 'wrap', group: 'arrange', name: t('actions.list.put_a_container_around_it'), words: t('actions.list.group_wrap_box'), keys: ['mod+g'], menu: true, build: true, when: (now) => mayWrap(now.places),
    run: (now) => {
      const patch = wrapOps(now.places);
      const [box] = patch;
      apply(now, patch, box?.op === 'insert' ? box.node.id : undefined);
      now.tools.say(t('actions.list.it_is_in_a_container'));
    } },
  { id: 'unwrap', group: 'arrange', name: t('actions.list.take_the_container_away'), words: t('actions.list.ungroup_unwrap'), keys: ['mod+shift+g'], menu: true, build: true, when: (now) => single(now) && mayUnwrap(now.one!),
    run: (now) => {
      apply(now, unwrapOps(now.one!), now.one!.node.children[0]!.id, now.one!.node.children.slice(1).map(({ id }) => id));
      now.tools.say(t('actions.list.what_was_in_the_container'));
    } },
  { id: 'part', group: 'arrange', name: t('actions.list.make_a_shared_part'), words: t('actions.list.component_reuse_save'), menu: true,
    build: true, when: (now) => single(now) && ['section', 'container'].includes(now.one!.node.kind) && !isRow(now.one!) && !!now.host.store.getState().page?.siteId, run: ({ host, tools, one }) => makePart(host, tools, one!.node) },

  // --- what it is and how it looks
  ...TURNS.map(([to, name]): Action => ({
    id: 'turn:' + to, group: 'look', name: t('actions.list.turn_into', { kind: name.toLowerCase() }), words: t('actions.list.type_change'), part: 'turn',
    build: true, when: (now) => single(now) && mayTurn(now.one!.node), on: ({ one }) => turnedNow(one!.node) === to,
    run: (now) => {
      if (turnedNow(now.one!.node) === to) return;
      apply(now, turnOps(now.one!, to), now.one!.node.id);
      now.tools.say(t('actions.list.it_is_a_now', { kind: name.toLowerCase() }));
    },
  })),
  ...SIDES.map(([side, name]): Action => ({
    id: 'align:' + side, group: 'look', name, part: 'align', build: true, when: (now) => aligns(now),
    run: (now) => {
      const at = atDevice(now.host.store.getState().device);
      apply(now, now.places.map(({ node }) => ({ op: 'set_style', id: node.id, prop: `${at}text-align`, value: side })));
    },
  })),
  { id: 'copy-look', group: 'look', name: t('actions.list.copy_the_look'), words: t('actions.list.style'), keys: ['mod+alt+c'], menu: true, build: true, when: (now) => wears(now),
    run: ({ host, tools }) => {
      const node = shownNode(host.store.getState());
      if (!node) return;
      try {
        localStorage.setItem(WORN, JSON.stringify(wornBy(node)));
        tools.tell(t('actions.list.the_look_is_copied_choose'));
      } catch {
        tools.tell(t('actions.list.this_browser_does_not_let'));
      }
    } },
  { id: 'paste-look', group: 'look', name: t('actions.list.paste_the_look'), words: t('actions.list.style'), keys: ['mod+alt+v'], menu: true, build: true, when: (now) => wears(now) && !!readWorn(stored(WORN)),
    run: (now) => {
      const worn = readWorn(stored(WORN));
      if (!worn) return;
      const state = now.host.store.getState();
      const patch = now.places.flatMap(({ node }) => (node.kind === 'part' ? [] : wearAll(shownNode(state, node.id) ?? node, worn)));
      apply(now, patch);
      now.tools[patch.length ? 'say' : 'tell'](patch.length ? t('actions.list.it_has_the_copied_look') : t('actions.list.it_looks_like_that_already'));
    } },
  { id: 'bare', group: 'look', name: t('actions.list.take_its_own_look_away'), words: t('actions.list.reset_style_clear'), menu: true,
    build: true, when: (now) => now.places.some(({ node }) => Object.keys(node.style ?? {}).length > 0 || !!(node.props as { look?: string }).look),
    run: (now) => {
      const state = now.host.store.getState();
      apply(now, now.places.flatMap(({ node }) => bareOps(shownNode(state, node.id) ?? node)));
      now.tools.tell(t('actions.list.it_looks_as_the_site'), now.places[0]!.node.id);
    } },

  // --- select
  { id: 'parent', group: 'select', name: t('actions.list.select_what_is_around_it'), words: t('actions.list.parent_outer_up'), keys: ['escape'], menu: true, when: ({ one }) => !!one && one.parent.kind !== 'page', run: ({ host, one, tools }) => (host.store.select(one!.parent.id), tools.focus()) },
  { id: 'child', group: 'select', name: t('actions.list.select_the_first_in_it'), words: t('actions.list.child_inner_down'), keys: ['enter'], when: ({ one }) => !!one?.node.children.length && one.node.kind !== 'part', run: ({ host, one, tools }) => (host.store.select(one!.node.children[0]!.id), tools.focus()) },
  { id: 'all', group: 'select', name: t('actions.list.select_all_beside_it'), words: t('actions.list.several_multiple'), keys: ['mod+a'], build: true, run: (now) => {
    const { one, root } = now;
    const all = (one?.parent ?? root).children.map(({ id }) => id);
    choose(now, one ? [one.node.id, ...all] : all);
  } },
  { id: 'more-up', group: 'select', name: t('actions.list.select_the_one_above_as'), words: t('actions.list.several_multiple_extend'), keys: ['shift+arrowup'], build: true, when: (now) => !!now.one, run: (now) => reach(now, 'up') },
  { id: 'more-down', group: 'select', name: t('actions.list.select_the_one_below_as'), words: t('actions.list.several_multiple_extend'), keys: ['shift+arrowdown'], build: true, when: (now) => !!now.one, run: (now) => reach(now, 'down') },

  // --- view
  { id: 'palette', group: 'view', name: t('actions.list.search_and_commands'), keys: ['mod+k'], run: ({ tools }) => tools.open('palette') },
  { id: 'keys', group: 'view', name: t('actions.list.keys'), words: t('actions.list.keyboard_shortcuts_help'), keys: ['?'], run: ({ tools }) => tools.open('keys') },
  { id: 'larger', group: 'view', name: t('actions.list.show_the_page_larger'), words: t('actions.list.zoom_in'), keys: ['+'], build: true, run: ({ host, tools }) => tools.say(percent(zoomBy(host, 1))) },
  { id: 'smaller', group: 'view', name: t('actions.list.show_the_page_smaller'), words: t('actions.list.zoom_out'), keys: ['-'], build: true, run: ({ host, tools }) => tools.say(percent(zoomBy(host, -1))) },
  { id: 'fit', group: 'view', name: t('actions.list.show_its_whole_width'), words: t('actions.list.zoom_fit'), keys: ['0'], build: true, run: ({ host, tools }) => (host.store.set({ zoom: null }), tools.say(t('actions.list.the_whole_width_shows'))) },
  { id: 'real', group: 'view', name: t('actions.list.show_it_in_its_real'), words: t('actions.list.zoom_100'), keys: ['1'], build: true, run: ({ host, tools }) => (host.store.set({ zoom: 1 }), tools.say(percent(1))) },
  { id: 'rulers', group: 'view', name: t('actions.list.rulers'), words: t('actions.list.measure_pixels'), build: true, on: ({ host }) => !!host.store.getState().rulers, run: ({ host }) => host.store.set({ rulers: !host.store.getState().rulers }) },
  ...DEVICES.map(({ id, label, w }, i): Action => ({ id: 'device:' + id, group: 'view', name: t('actions.list.show_it_on', { device: label.toLowerCase() }), words: t('actions.list.screen_width_preview'), keys: ['mod+alt+' + (i + 1)], on: ({ host }) => host.store.getState().device === id,
    run: ({ host, tools }) => (host.store.setDevice(id), tools.say(t('actions.list.the_page_is_pixels_wide', { width: w }))) })),
  { id: 'panels', group: 'view', name: t('actions.list.hide_or_show_the_panels'), words: t('actions.list.focus_full_screen'), keys: ['mod+.'], run: () => click('.focus-toggle, .action-list > .focus-menu') },
  { id: 'mode', group: 'view', name: ({ build }) => (build ? t('actions.list.go_to_edit') : t('actions.list.go_to_build')), words: t('actions.list.mode_write_design'), when: () => can('design'), run: ({ build }) => switchMode(build ? 'edit' : 'build') },

  // --- page
  { id: 'undo', group: 'page', name: t('actions.list.undo'), keys: ['mod+z'], when: ({ host }) => host.store.canUndo(), run: ({ host }) => host.store.undo() },
  { id: 'redo', group: 'page', name: t('actions.list.redo'), keys: ['mod+shift+z', 'mod+y'], when: ({ host }) => host.store.canRedo(), run: ({ host }) => host.store.redo() },
  { id: 'save', group: 'page', name: t('actions.list.save_now'), keys: ['mod+s'], when: writes, run: ({ host, tools }) => void host.flushPersist().then(() => tools.tell(t('actions.list.everything_is_saved')), (cause: unknown) => tools.tell(messageOf(cause))) },
  { id: 'view', group: 'page', name: t('actions.list.view_the_page'), words: t('actions.list.preview_visitors'), keys: ['mod+alt+enter'], when: () => !!document.querySelector('.topbar > .view-page'), run: () => click('.topbar > .view-page') },
  { id: 'publish', group: 'page', name: t('actions.list.go_to_publish'), keys: ['mod+enter'], when: () => !!document.querySelector('.topbar > .publish'), run: () => document.querySelector<HTMLElement>('.topbar > .publish')?.focus() },
];

/** Moves of the keyboard that the canvas makes by itself, for the list of keys. */
export const MOVES: { group: Group; name: string; keys: string[] }[] = [
  { group: 'select', name: t('actions.list.select_the_next_or_the'), keys: ['arrowdown', 'arrowup'] },
  { group: 'select', name: t('actions.list.go_to_the_tools_of'), keys: ['tab'] },
];

function shift(now: Now, dir: 'up' | 'down'): void {
  apply(now, shiftOps(now.places, dir));
  const at = placeOf(now.host.store.getState().page!.root, now.places[0]!.node.id);
  if (at) now.tools.say(t('actions.list.place_of', { what: naming(now), place: at.index + 1, count: at.parent.children.length }));
}

function choose({ host, tools }: Now, ids: NodeId[]): void {
  const [first, ...rest] = [...new Set(ids)];
  if (!first) return;
  host.store.select(first);
  host.store.set({ also: rest });
  tools.say(t('actions.list.chosen', { count: rest.length + 1 }));
}
const reach = (now: Now, dir: 'up' | 'down') => choose(now, reachOut(now.root, [now.one!.node.id, ...now.places.map(({ node }) => node.id)], dir));

export const nameOf = (action: Action, now: Now): string => (typeof action.name === 'string' ? action.name : action.name(now));

/** What fits now, in the order of the groups. */
export const fitting = (now: Now): Action[] => ACTIONS.filter((action) => (!action.build || design(now)) && (action.when?.(now) ?? true));

/** The one that answers to these keys now. */
export const forKeys = (keys: string, now: Now): Action | undefined => fitting(now).find((action) => action.keys?.includes(keys));
