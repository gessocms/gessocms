import { chainCommands, createParagraphNear, exitCode, lift, setBlockType, toggleMark, wrapIn } from 'prosemirror-commands';
import { Fragment, type Attrs, MarkType, Node, NodeType } from 'prosemirror-model';
import { liftListItem, sinkListItem, splitListItem, wrapInList } from 'prosemirror-schema-list';
import { NodeSelection, Selection, TextSelection, type Command, type EditorState, type Transaction } from 'prosemirror-state';
import { TableMap, addRowAfter, deleteTable, goToNextCell, isInTable } from 'prosemirror-tables';
import { fileKind, mediaId } from './allow';
import { schema } from './schema';
import type { Picture } from './uploads';
import { t } from '../words';

const { nodes: n, marks: m } = schema;

export function markActive(state: EditorState, type: MarkType): boolean {
  const { from, to, empty, $from } = state.selection;
  if (empty) return !!type.isInSet(state.storedMarks ?? $from.marks());
  return state.doc.rangeHasMark(from, to, type);
}

/** The innermost node around the cursor, or selected, that passes. */
export function around(state: EditorState, test: (node: Node) => boolean): { node: Node; pos: number; depth: number } | null {
  const { selection } = state;
  if (selection instanceof NodeSelection && test(selection.node)) {
    return { node: selection.node, pos: selection.from, depth: selection.$from.depth + 1 };
  }
  const { $from } = selection;
  for (let depth = $from.depth; depth > 0; depth--) {
    if (test($from.node(depth))) return { node: $from.node(depth), pos: $from.before(depth), depth };
  }
  return null;
}

const isList = (node: Node) => node.type === n.bullet_list || node.type === n.ordered_list;

export type BlockKind = 'text' | 'h2' | 'h3' | 'h4' | 'bullets' | 'numbers' | 'tasks' | 'quote' | 'code' | 'mixed';

/** What the line at the cursor is, for the style menu. */
export function blockKind(state: EditorState): BlockKind {
  const { parent } = state.selection.$from;
  if (parent.type === n.code_block) return 'code';
  if (parent.type === n.heading) return parent.attrs.level <= 4 ? (`h${parent.attrs.level}` as BlockKind) : 'mixed';
  const holder = around(state, (node) => node.type === n.list_item || node.type === n.blockquote || node.type === n.table);
  if (holder?.node.type === n.blockquote) return 'quote';
  if (holder?.node.type === n.list_item) {
    if (holder.node.attrs.checked !== null) return 'tasks';
    return state.doc.resolve(holder.pos).parent.type === n.ordered_list ? 'numbers' : 'bullets';
  }
  return 'text';
}

/** Make every item of the list at `pos` a task, or none of them. */
function markTasks(tr: Transaction, pos: number, checked: boolean | null) {
  tr.doc.nodeAt(pos)?.forEach((item, offset) => {
    if ((item.attrs.checked === null) !== (checked === null)) tr.setNodeAttribute(pos + 1 + offset, 'checked', checked);
  });
}

/** Turn lines into a list, one kind of list into another, or a list back into lines. */
export function toggleList(kind: 'bullets' | 'numbers' | 'tasks'): Command {
  return (state, dispatch, view) => {
    if (blockKind(state) === kind) return liftListItem(n.list_item)(state, dispatch, view);
    const type = kind === 'numbers' ? n.ordered_list : n.bullet_list;
    const checked = kind === 'tasks' ? false : null;
    const list = around(state, isList);
    if (list) {
      const tr = state.tr.setNodeMarkup(list.pos, type);
      markTasks(tr, list.pos, checked);
      dispatch?.(tr.scrollIntoView());
      return true;
    }
    return wrapInList(type)(state, dispatch && ((tr) => {
      const { $from } = tr.selection;
      let depth = $from.depth;
      while (depth > 0 && !isList($from.node(depth))) depth--;
      if (depth > 0) markTasks(tr, $from.before(depth), checked);
      dispatch(tr);
    }));
  };
}

export function toggleQuote(): Command {
  return (state, dispatch, view) =>
    blockKind(state) === 'quote' ? lift(state, dispatch, view) : wrapIn(n.blockquote)(state, dispatch, view);
}

/** Make the selected lines a heading, plain text or code. Out of a list, a heading stands on its own. */
export function setBlock(type: NodeType, attrs: Record<string, unknown> | null = null): Command {
  return (state, dispatch, view) => {
    if (type !== n.paragraph && setBlockType(type, attrs)(state, dispatch, view)) return true;
    if (type === n.paragraph) {
      if (state.selection.$from.parent.type !== n.paragraph) return setBlockType(type)(state, dispatch, view);
      const kind = blockKind(state);
      if (kind === 'quote') return lift(state, dispatch, view);
      if (kind !== 'text') return liftListItem(n.list_item)(state, dispatch, view);
    }
    return false;
  };
}

/** Put a block at the cursor: in place of an empty line, else after the current one. */
export function insertBlock(node: Node, into?: (pos: number, tr: Transaction) => Selection | null): Command {
  return (state, dispatch) => {
    // A picture that comes while one of a gallery is selected goes beside it.
    if (node.type === n.figure && galleryAt(state) && state.selection instanceof NodeSelection) return insertPictures([node.attrs])(state, dispatch);
    const { $from } = state.selection;
    const depth = $from.depth;
    const line = depth > 0 && $from.parent.isTextblock ? $from.parent : null;
    const empty = line?.type === n.paragraph && line.content.size === 0;
    let from = depth === 0 ? state.selection.to : $from.after(depth);
    let to = from;
    if (empty) from = $from.before(depth);
    // Where it does not fit, such as a table in a cell or anything in a caption, go up.
    let $at = state.doc.resolve(from);
    while ($at.depth > 0 && !$at.parent.canReplaceWith($at.index(), $at.index(), node.type)) {
      from = to = $at.after();
      $at = state.doc.resolve(from);
    }
    if (!dispatch) return true;
    const tr = state.tr.replaceWith(from, to, node);
    const at = tr.mapping.map(from, -1);
    if (at + node.nodeSize >= tr.doc.content.size) tr.insert(tr.doc.content.size, n.paragraph.create());
    tr.setSelection(into?.(at, tr) ?? Selection.near(tr.doc.resolve(at + node.nodeSize), 1));
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/** A box around the selected lines, or an empty one after a line that cannot stand in it. */
export const insertCallout: Command = chainCommands(wrapIn(n.callout), insertBlock(n.callout.create(null, n.paragraph.create()), (pos, tr) => TextSelection.create(tr.doc, pos + 2)));

export const insertFold = insertBlock(n.details.create(null, [n.summary.create(), n.paragraph.create()]), (pos, tr) => TextSelection.create(tr.doc, pos + 2));

export const insertButton = (link: Link, label: string) => insertBlock(n.button.create(link, schema.text(label)));

export const isPart = (node: Node) => [n.callout, n.details, n.button].includes(node.type);

/** Take the callout or the fold away and leave what is in it. A button becomes a line with a link. */
export function takeOut(pos: number): Command {
  return (state, dispatch) => {
    const node = state.doc.nodeAt(pos);
    if (!node || !isPart(node)) return false;
    if (!dispatch) return true;
    const line = (words: Fragment) => n.paragraph.create(null, words);
    const { href, target, rel } = node.attrs;
    const inside = node.type === n.button
      ? [line(node.textContent ? Fragment.from(schema.text(node.textContent, [m.link.create({ href, target, rel })])) : Fragment.empty)]
      : node.content.content.flatMap((one) => (one.type !== n.summary ? [one] : one.content.size ? [line(one.content)] : []));
    const tr = state.tr.replaceWith(pos, pos + node.nodeSize, inside);
    const at = state.selection.from - (node.type === n.button ? 0 : 1);
    dispatch(tr.setSelection(Selection.near(tr.doc.resolve(Math.min(Math.max(at, pos), tr.doc.content.size)))).scrollIntoView());
    return true;
  };
}

/** The gallery that the selected picture, or the caption with the cursor, is in. */
export const galleryAt = (state: EditorState) => around(state, (node) => node.type === n.gallery);

/** Pictures beside each other: behind the last one of the gallery at the cursor, or in a new one. */
export const insertPictures = (pictures: Attrs[]): Command => (state, dispatch) => {
  const figures = pictures.map((attrs) => n.figure.create(attrs));
  if (!figures.length) return false;
  const gallery = galleryAt(state);
  if (!gallery) return insertBlock(n.gallery.create(null, figures), (pos, tr) => NodeSelection.create(tr.doc, pos + 1))(state, dispatch);
  const end = gallery.pos + gallery.node.nodeSize - 1;
  const tr = state.tr.insert(end, figures);
  dispatch?.(tr.setSelection(NodeSelection.create(tr.doc, end)).scrollIntoView());
  return true;
};

export const insertRule = insertBlock(n.horizontal_rule.create());

export function insertTable(rows = 3, columns = 3): Command {
  return (state, dispatch) => {
    if (isInTable(state)) return false;
    const row = (type: NodeType) => n.table_row.create(null, Array.from({ length: columns }, () => type.createAndFill() as Node));
    const table = n.table.create(null, [row(n.table_header), ...Array.from({ length: rows - 1 }, () => row(n.table_cell))]);
    return insertBlock(table, (pos, tr) => TextSelection.near(tr.doc.resolve(pos + 3)))(state, dispatch);
  };
}

const firstRow = (table: Node) => {
  const map = TableMap.get(table);
  return map.cellsInRect({ left: 0, right: map.width, top: 0, bottom: 1 }).map((pos) => ({ pos, cell: table.nodeAt(pos) as Node }));
};

/** Whether the first row of the table names its columns. */
export const hasHeadingRow = (table: Node) => firstRow(table).every(({ cell }) => cell.type === n.table_header);

/** Make the first row a heading, or an ordinary row again, wherever in the table the cursor is. */
export const toggleHeadingRow: Command = (state, dispatch) => {
  const table = around(state, (node) => node.type === n.table);
  if (!table) return false;
  const type = hasHeadingRow(table.node) ? n.table_cell : n.table_header;
  const tr = state.tr;
  for (const { pos, cell } of firstRow(table.node)) tr.setNodeMarkup(table.pos + 1 + pos, type, cell.attrs);
  dispatch?.(tr);
  return true;
};

/** How a text shows a library file: a picture, a player or a link to the file, by its name without the ending. */
export function shownAs({ src, alt, name = '', width, height }: Picture): Attrs {
  const size = { src, width: width || null, height: height || null };
  return mediaId(src) ? { ...size, alt } : { ...size, kind: fileKind(src), name: alt || name.replace(/\.\w{1,5}$/, '').trim() || t('richtext.commands.file') };
}

/** A picture, or with a `kind` a film, a recording or a file. */
export const insertMedia = (attrs: Attrs) =>
  insertBlock((attrs.kind ? n.file : n.figure).create({ src: '', ...attrs }), (pos, tr) => NodeSelection.create(tr.doc, pos));

export const insertEmbed = (url: string) =>
  insertBlock(n.embed.create({ url }), (pos, tr) => NodeSelection.create(tr.doc, pos));

export type Link = { href: string; target?: string | null; rel?: string | null };

/** The whole link at the cursor, or the selection. */
export function linkRange(state: EditorState): { from: number; to: number; link: Link | null } {
  const { from, to, empty, $from } = state.selection;
  if (!empty) {
    let link: Link | null = null;
    state.doc.nodesBetween(from, to, (node) => {
      link ??= (m.link.isInSet(node.marks)?.attrs as Link | undefined) ?? null;
    });
    return { from, to, link };
  }
  const { parent } = $from;
  const start = $from.start();
  const before = parent.childBefore($from.parentOffset);
  const after = parent.childAfter($from.parentOffset);
  const mark = m.link.isInSet(before.node?.marks ?? []) ?? m.link.isInSet(after.node?.marks ?? []);
  if (!mark) return { from, to, link: null };
  let first = mark.isInSet(before.node?.marks ?? []) ? before.index : after.index;
  let last = first;
  while (first > 0 && mark.isInSet(parent.child(first - 1).marks)) first--;
  while (last + 1 < parent.childCount && mark.isInSet(parent.child(last + 1).marks)) last++;
  let offset = 0;
  for (let i = 0; i < first; i++) offset += parent.child(i).nodeSize;
  let end = offset;
  for (let i = first; i <= last; i++) end += parent.child(i).nodeSize;
  return { from: start + offset, to: start + end, link: mark.attrs as Link };
}

/** Link the selection, change the link at the cursor, or write `label` as a new link. */
export function setLink(link: Link | null, label = ''): Command {
  return (state, dispatch) => {
    let { from, to } = linkRange(state);
    if (!dispatch) return true;
    const tr = state.tr;
    if (link && from !== to) {
      // Choosing a word often takes the space beside it along.
      const chosen = state.doc.textBetween(from, to, '\n', '\ufffc');
      const { $from, $to } = state.selection;
      if (chosen.trim() && $from.sameParent($to)) {
        from += chosen.length - chosen.trimStart().length;
        to -= chosen.length - chosen.trimEnd().length;
      }
    }
    if (!link) tr.removeMark(from, to, m.link);
    else {
      const mark = m.link.create(link);
      if (from === to) tr.insert(from, schema.text(label || link.href, [...(state.storedMarks ?? state.selection.$from.marks()), mark]));
      else tr.addMark(from, to, mark);
    }
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/** A new line in a list: a task starts undone. */
const splitItem: Command = (state, dispatch, view) => {
  const item = around(state, (node) => node.type === n.list_item);
  return splitListItem(n.list_item, item && item.node.attrs.checked !== null ? { checked: false } : undefined)(state, dispatch, view);
};

export const lineBreak: Command = chainCommands(exitCode, (state, dispatch) => {
  dispatch?.(state.tr.replaceSelectionWith(n.hard_break.create(), true).scrollIntoView());
  return true;
});

/** Backspace at the start of a line undoes what the line is, before it joins the one above. */
export const softenLine: Command = (state, dispatch, view) => {
  const { $from, empty } = state.selection;
  if (!empty || $from.parentOffset > 0) return false;
  if ($from.parent.type === n.heading || ($from.parent.type === n.code_block && !$from.parent.content.size)) {
    return setBlockType(n.paragraph)(state, dispatch, view);
  }
  if ($from.parent.type === n.summary || $from.parent.type === n.button) return takeOut($from.before($from.parent.type === n.summary ? -1 : undefined))(state, dispatch);
  // The line that is always there stays apart from what it opens.
  if ($from.depth > 1 && $from.index(-1) === 1 && $from.node(-1).type === n.details) {
    dispatch?.(state.tr.setSelection(TextSelection.create(state.doc, $from.before() - 1)).scrollIntoView());
    return true;
  }
  if ($from.depth > 1 && $from.index(-1) === 0 && $from.node(-1).type === n.list_item) {
    return liftListItem(n.list_item)(state, dispatch, view);
  }
  return false;
};

/** Enter in the caption of a picture or a file, or on a button, goes on after it. In a line that folds out, it goes into what that opens. */
const leaveCaption: Command = (state, dispatch, view) => {
  const { selection } = state;
  const { parent } = selection.$from;
  if (parent.type === n.summary) {
    dispatch?.(state.tr.setSelection(Selection.near(state.doc.resolve(selection.$to.after() + 1))).scrollIntoView());
    return true;
  }
  const gallery = galleryAt(state);
  if (gallery) return dispatch ? after(state, dispatch, gallery.pos + gallery.node.nodeSize) : true;
  if (selection instanceof NodeSelection && selection.node.isBlock) return createParagraphNear(state, dispatch, view);
  if (![n.figure, n.embed, n.file, n.button].includes(parent.type)) return false;
  return dispatch ? after(state, dispatch, selection.$from.after()) : true;
};

function after(state: EditorState, dispatch: (tr: Transaction) => void, pos: number): true {
  const tr = state.tr.insert(pos, n.paragraph.create());
  dispatch(tr.setSelection(TextSelection.create(tr.doc, pos + 1)).scrollIntoView());
  return true;
}

export const enter = chainCommands(leaveCaption, splitItem);

const inCode: (text: string) => Command = (text) => (state, dispatch) => {
  if (state.selection.$from.parent.type !== n.code_block) return false;
  dispatch?.(state.tr.insertText(text).scrollIntoView());
  return true;
};

/** Move on to the next cell. After the last one, start a new row. */
const nextCell: Command = (state, dispatch, view) => {
  if (goToNextCell(1)(state, dispatch, view)) return true;
  if (!isInTable(state) || !view) return false;
  addRowAfter(state, dispatch);
  return goToNextCell(1)(view.state, dispatch, view);
};

const isInList: Command = (state) => around(state, (node) => node.type === n.list_item) !== null;

export const tab = chainCommands(nextCell, inCode('  '), sinkListItem(n.list_item), isInList);
export const shiftTab = chainCommands(goToNextCell(-1), liftListItem(n.list_item), isInList);

/** Move the block with the cursor past the one above or below. */
export function moveBlock(by: 1 | -1): Command {
  return (state, dispatch) => {
    const { $from, $to } = state.selection;
    // An item moves in its list and a picture in its gallery, anything else as a whole.
    let depth = 1;
    if (state.selection instanceof NodeSelection && $from.parent.type === n.gallery) depth = $from.depth + 1;
    else for (let d = $from.depth; d > 0; d--) {
      if ($from.node(d).type === n.list_item) {
        depth = d;
        break;
      }
    }
    if ($from.depth < depth && !(state.selection instanceof NodeSelection)) return false;
    const range = $from.blockRange($to, (node) => node === $from.node(depth - 1));
    if (!range) return false;
    const { parent, startIndex, endIndex, start, end } = range;
    const other = by < 0 ? startIndex - 1 : endIndex;
    if (other < 0 || other >= parent.childCount) return false;
    if (dispatch) {
      const size = parent.child(other).nodeSize;
      const tr = state.tr;
      const moved = parent.child(other);
      const { anchor, head } = state.selection;
      if (by < 0) tr.delete(start - size, start).insert(end - size, moved);
      else tr.delete(end, end + size).insert(start, moved);
      const shift = by * size;
      tr.setSelection(
        state.selection instanceof NodeSelection
          ? NodeSelection.create(tr.doc, state.selection.from + shift)
          : TextSelection.create(tr.doc, anchor + shift, head + shift),
      );
      dispatch(tr.scrollIntoView());
    }
    return true;
  };
}

/** Rows and columns of the table at the cursor. */
export function tableSize(state: EditorState): { rows: number; columns: number } | null {
  const table = around(state, (node) => node.type === n.table);
  if (!table) return null;
  const map = TableMap.get(table.node);
  return { rows: map.height, columns: map.width };
}

export function setAttrs(pos: number, attrs: Record<string, unknown>): Command {
  return (state, dispatch) => {
    const node = state.doc.nodeAt(pos);
    if (!node) return false;
    const tr = state.tr;
    for (const [name, value] of Object.entries(attrs)) tr.setNodeAttribute(pos, name, value);
    if (state.selection instanceof NodeSelection && state.selection.from === pos) tr.setSelection(NodeSelection.create(tr.doc, pos));
    dispatch?.(tr);
    return true;
  };
}

export function removeAt(pos: number): Command {
  return (state, dispatch) => {
    const $pos = state.doc.resolve(pos);
    // With its last picture a gallery goes too.
    if ($pos.parent.type === n.gallery && $pos.parent.childCount === 1) pos = $pos.before();
    const node = state.doc.nodeAt(pos);
    if (!node) return false;
    dispatch?.(state.tr.delete(pos, pos + node.nodeSize).scrollIntoView());
    return true;
  };
}

export { deleteTable, toggleMark };
