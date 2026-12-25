/** The labels of the editor: what stands on its buttons, menu entries, tabs and titles. checks/words.test.mjs looks at them. */
import blocks from '../../crates/gesso-core/src/blocks.json' with { type: 'json' };
import sections from '../../crates/gesso-core/src/sections.json' with { type: 'json' };
import { read, sources } from './texts.mjs';
import { calls, readBooks } from './words.mjs';

const ELEMENTS = /^(button|Button|Tool|Title|h1|h2|h3|summary|legend)$/;
const ATTRIBUTES = { title: /^(Dialog|button|Button)$/, label: /^(Menu|Tool|optgroup)$/, 'aria-label': /^(button|Button|Tool)$/ };
const CONSTANTS = /^(SITE_TABS|SETTINGS_TABS|GROUPS|PANELS|FILTERS|KINDS|PANEL_LABELS)$/;

const nameOf = (element) => element?.openingElement?.name.name ?? '';

function isLabel(path) {
  for (let at = path.length - 1; at >= 0; at--) {
    const node = path[at];
    if (node.type === 'JSXAttribute') return ATTRIBUTES[node.name.name]?.test(path[at - 1].name.name) ?? false;
    if (node.type === 'JSXElement') return ELEMENTS.test(nameOf(node));
    if (node.type === 'Property') {
      if (node.key.name === 'label') return true;
      const constant = path.slice(0, at).findLast((one) => one.type === 'VariableDeclarator');
      return CONSTANTS.test(constant?.id.name ?? '');
    }
    if (!/^(JSXExpressionContainer|ConditionalExpression|LogicalExpression|ObjectExpression)$/.test(node.type)) return false;
  }
  return false;
}

/** `[key, text]` for every label. What is filled in is left out of the text. */
export function labels() {
  const books = readBooks();
  const found = new Map();
  for (const file of sources())
    for (const { key, path } of calls(file, read(file))) {
      if (!isLabel(path)) continue;
      const dot = key.indexOf('.');
      const message = books[key.slice(0, dot)]?.[key.slice(dot + 1)];
      // `dashed` in a list of lines is a value, not the name of something to press.
      if (typeof message === 'string' && /^\p{Ll}[\p{Ll}-]*$/u.test(message)) continue;
      if (message !== undefined) found.set(key, typeof message === 'string' ? message : message.other);
    }
  for (const [kind, { name, choices = [] }] of Object.entries(blocks)) {
    found.set(`blocks.${kind}`, name);
    for (const choice of choices) found.set(`blocks.${kind}.${choice.id}`, choice.name);
  }
  for (const [id, { name }] of Object.entries(sections)) found.set(`sections.${id}`, name);
  return found;
}

export const bare = (text) => text.replace(/\{\w+\}/g, '').replace(/[←→›‹×…“”"•·+]/g, '').replace(/\s+/g, ' ').trim();

if (process.argv[1] === import.meta.filename) for (const [key, text] of labels()) console.log(`${key}\t${bare(text)}`);
