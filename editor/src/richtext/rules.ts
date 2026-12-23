import { baseKeymap, chainCommands, setBlockType, toggleMark } from 'prosemirror-commands';
import { redo, undo } from 'prosemirror-history';
import { InputRule, inputRules, textblockTypeInputRule, undoInputRule, wrappingInputRule } from 'prosemirror-inputrules';
import type { MarkType } from 'prosemirror-model';
import { TextSelection, type Command, type Plugin } from 'prosemirror-state';
import { completeLink, linkOf } from './allow';
import { enter, insertBlock, lineBreak, moveBlock, setBlock, shiftTab, softenLine, tab, toggleList, toggleQuote } from './commands';
import { fullLanguage } from './languages';
import { schema } from './schema';

const { nodes: n, marks: m } = schema;

/** `**bold**` and the like: `open` characters on both sides, the last one just typed. */
function around(pattern: RegExp, type: MarkType, open: number): InputRule {
  return new InputRule(
    pattern,
    (state, match, start, end) => {
      const [, before, inner] = match;
      const from = start + before.length;
      if (!state.doc.resolve(from).parent.type.allowsMarkType(type)) return null;
      const tr = state.tr;
      if (open > 1) tr.delete(end - (open - 1), end);
      tr.delete(from, from + open);
      tr.addMark(from, from + inner.length, type.create());
      return tr.removeStoredMark(type);
    },
    { inCodeMark: false },
  );
}

const linkRule = new InputRule(
  /(^|[^!])\[([^\]]+)\]\(([^()\s]+)\)$/,
  (state, match, start, end) => {
    const [, before, label, url] = match;
    const href = completeLink(url);
    if (!href) return null;
    const from = start + before.length;
    return state.tr.replaceWith(from, end, schema.text(label, [m.link.create({ href })])).removeStoredMark(m.link);
  },
  { inCodeMark: false },
);

/** An address followed by a space becomes a link. */
const addressRule = new InputRule(
  /(^|\s)((?:https?:\/\/|www\.)[^\s<>"']*[^\s<>"'.,;:!?)\]])([.,;:!?)\]]*)(\s)$/,
  (state, match, start, end) => {
    const [, before, url, , space] = match;
    const from = start + before.length;
    const href = linkOf(url.startsWith('www.') ? `https://${url}` : url);
    if (!href || state.doc.rangeHasMark(from, end, m.link)) return null;
    return state.tr.insertText(space, end).addMark(from, from + url.length, m.link.create({ href })).removeStoredMark(m.link);
  },
  { inCodeMark: false },
);

const taskRule = new InputRule(/^\s*\[([ xX]?)\]\s$/, (state, match, start, end) => {
  const checked = match[1].toLowerCase() === 'x';
  const { $from } = state.selection;
  const tr = state.tr.delete(start, end);
  if ($from.depth > 1 && $from.node(-1).type === n.list_item) return tr.setNodeAttribute($from.before(-1), 'checked', checked);
  const range = tr.doc.resolve(start).blockRange();
  if (!range || $from.parent.type !== n.paragraph) return null;
  tr.wrap(range, [{ type: n.bullet_list }, { type: n.list_item, attrs: { checked } }]);
  return tr;
});

const lineRule = new InputRule(/^(?:---|\*\*\*|___)$/, (state) => {
  const { $from } = state.selection;
  if ($from.parent.type !== n.paragraph || $from.parentOffset !== $from.parent.content.size) return null;
  const tr = state.tr.delete($from.start(), $from.end());
  // The line is empty now, so the rule takes its place.
  insertBlock(n.horizontal_rule.create())(state.apply(tr), (next) => {
    for (const step of next.steps) tr.step(step);
    tr.setSelection(TextSelection.near(tr.doc.resolve(next.selection.from)));
  });
  return tr;
});

export const typing: Plugin = inputRules({
  rules: [
    // The page has the only first-level heading, so `#` is the second level too.
    textblockTypeInputRule(/^(#{1,4})\s$/, n.heading, (match) => ({ level: Math.max(2, match[1].length) })),
    wrappingInputRule(/^\s*>\s$/, n.blockquote),
    wrappingInputRule(/^\s*[-+*]\s$/, n.bullet_list),
    wrappingInputRule(/^\s*(\d{1,5})[.)]\s$/, n.ordered_list, (match) => ({ start: Math.max(1, Number(match[1])) }), (match, node) => node.childCount + node.attrs.start === Number(match[1])),
    textblockTypeInputRule(/^```([a-z0-9+#._-]{0,32})\s$/, n.code_block, (match) => ({ language: fullLanguage(match[1]) })),
    taskRule,
    lineRule,
    linkRule,
    addressRule,
    around(/(^|[\s([{—-])\*\*([^\s*](?:[^*]*[^\s*])?)\*\*$/, m.strong, 2),
    around(/(^|[\s([{—-])__([^\s_](?:[^_]*[^\s_])?)__$/, m.strong, 2),
    around(/(^|[\s([{—-])\*([^\s*](?:[^*]*[^\s*])?)\*$/, m.em, 1),
    around(/(^|[\s([{—-])_([^\s_](?:[^_]*[^\s_])?)_$/, m.em, 1),
    around(/(^|[\s([{—-])~~([^\s~](?:[^~]*[^\s~])?)~~$/, m.strike, 2),
    around(/(^|[\s([{—-])==([^\s=](?:[^=]*[^\s=])?)==$/, m.highlight, 2),
    around(/(^|[\s([{—-])`([^`]+)`$/, m.code, 1),
  ],
});

/** Three backquotes and Enter start a code block. */
const fence: Command = (state, dispatch) => {
  const { $from, empty } = state.selection;
  const found = /^```([a-z0-9+#._-]{0,32})$/.exec($from.parent.textContent);
  if (!empty || !found || $from.parent.type !== n.paragraph) return false;
  if (dispatch) {
    const cleared = state.tr.delete($from.start(), $from.end());
    const start = cleared.selection.from;
    dispatch(cleared.setBlockType(start, start, n.code_block, { language: fullLanguage(found[1]) }).scrollIntoView());
  }
  return true;
};

export const keys: Record<string, Command> = {
  ...baseKeymap,
  Enter: chainCommands(fence, enter, baseKeymap.Enter),
  'Shift-Enter': lineBreak,
  'Mod-Enter': lineBreak,
  Backspace: chainCommands(undoInputRule, softenLine, baseKeymap.Backspace),
  Tab: tab,
  'Shift-Tab': shiftTab,
  'Alt-ArrowUp': moveBlock(-1),
  'Alt-ArrowDown': moveBlock(1),
  'Mod-z': undo,
  'Mod-Shift-z': redo,
  'Mod-y': redo,
  'Mod-b': toggleMark(m.strong),
  'Mod-i': toggleMark(m.em),
  'Mod-u': toggleMark(m.underline),
  'Mod-e': toggleMark(m.code),
  'Mod-Shift-x': toggleMark(m.strike),
  'Mod-Shift-h': toggleMark(m.highlight),
  'Mod-,': toggleMark(m.sub),
  'Mod-.': toggleMark(m.sup),
  'Mod-Alt-0': setBlock(n.paragraph),
  'Mod-Alt-1': setBlockType(n.heading, { level: 2 }),
  'Mod-Alt-2': setBlockType(n.heading, { level: 2 }),
  'Mod-Alt-3': setBlockType(n.heading, { level: 3 }),
  'Mod-Alt-4': setBlockType(n.heading, { level: 4 }),
  'Mod-Alt-c': setBlockType(n.code_block),
  'Mod-Shift-7': toggleList('numbers'),
  'Mod-Shift-8': toggleList('bullets'),
  'Mod-Shift-9': toggleList('tasks'),
  'Mod-Shift-b': toggleQuote(),
};
