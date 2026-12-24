/**
 * Moves the texts in the source of the editor into the catalogue in src/words/en,
 * word for word. Run it after writing or merging code with texts in it:
 *
 *     node scripts/words.mjs
 *
 * What is in the catalogue already keeps its name. Texts that nothing shows any
 * more are taken out.
 */
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse, read, sources, SRC, texts } from './texts.mjs';

const EN = join(SRC, 'words/en');

/** `pages/Site.tsx` → the file `pages.json` and names that start with `Site.` */
export function placeOf(file) {
  const parts = file.replace(/\.tsx?$/, '').split('/');
  return parts.length === 1 ? { book: 'app', chapter: parts[0] } : { book: parts[0], chapter: parts.slice(1).join('.') };
}

export function readBooks() {
  const books = {};
  if (existsSync(EN)) for (const file of readdirSync(EN)) books[file.slice(0, -5)] = JSON.parse(readFileSync(join(EN, file), 'utf8'));
  return books;
}

const slug = (message) =>
  message.replace(/\{\w+\}/g, ' ').normalize('NFKD').replace(/[^\w\s-]/g, '').toLowerCase().split(/[\s_-]+/).filter(Boolean).slice(0, 5).join('_').slice(0, 40).replace(/_$/, '') || 'text';

/** What a filled in expression is called in the message. */
function nameFor(node) {
  switch (node.type) {
    case 'JSXExpressionContainer':
      return nameFor(node.expression);
    case 'JSXElement':
      return nameFor(node.openingElement.name).toLowerCase();
    case 'Identifier':
    case 'JSXIdentifier':
      return node.name;
    case 'MemberExpression':
      return node.property.name === 'length' ? 'count' : nameFor(node.computed ? node.object : node.property);
    case 'CallExpression':
      return node.callee.type === 'MemberExpression' && /^(to\w+|join|slice|trim|filter|map|format|replace)$/.test(node.callee.property.name ?? '') ? nameFor(node.callee.object) : node.arguments[0] && node.callee.type === 'Identifier' ? nameFor(node.arguments[0]) : nameFor(node.callee);
    case 'TSNonNullExpression':
    case 'TSAsExpression':
    case 'ChainExpression':
    case 'ParenthesizedExpression':
      return nameFor(node.expression);
    case 'LogicalExpression':
      return nameFor(node.left);
    default:
      return 'value';
  }
}

const quoted = (text) => "'" + text.replaceAll('\\', '\\\\').replaceAll("'", "\\'").replaceAll('\n', '\\n') + "'";

/** The file with its texts replaced by `t(…)`, and what the catalogue gets. */
export function move(file, code, book) {
  const { book: name, chapter } = placeOf(file);
  const found = texts(file, code).sort((a, b) => a.start - b.start || b.end - a.end);
  if (!found.length) return { code, moved: [] };
  const moved = [];
  const keyOf = (message) => {
    const taken = Object.entries(book).find(([key, text]) => key.startsWith(chapter + '.') && !key.slice(chapter.length + 1).includes('.') && text === message);
    if (taken) return taken[0];
    const base = `${chapter}.${slug(message)}`;
    let key = base;
    for (let n = 2; key in book; n++) key = `${base}_${n}`;
    book[key] = message;
    return key;
  };
  /** The code of a range with the texts inside replaced. */
  const between = (start, end, inside) => {
    let out = '';
    let from = start;
    for (let at = 0; at < inside.length; at++) {
      const text = inside[at];
      if (text.start < from) continue;
      let [first, last] = [text.start, text.end];
      const parts = [...text.parts];
      if (text.how === 'jsx') {
        // Spaces around it stay where they are.
        first += /^\s*/.exec(code.slice(first, last))[0].length;
        last -= /\s*$/.exec(code.slice(first, last))[0].length;
        if (typeof parts[0] === 'string') parts[0] = parts[0].replace(/^ +/, '');
        if (typeof parts.at(-1) === 'string') parts.push(parts.pop().replace(/ +$/, ''));
      }
      const filled = new Map();
      const names = new Set();
      let message = '';
      for (const part of parts) {
        if (typeof part === 'string') {
          message += part;
          continue;
        }
        const base = nameFor(part).replace(/^\W+|\W/g, '') || 'value';
        let called = base;
        for (let n = 2; names.has(called); n++) called = base + n;
        names.add(called);
        const node = part.type === 'JSXExpressionContainer' ? part.expression : part;
        filled.set(called, between(node.start, node.end, found.filter((other) => other !== text && other.start >= node.start && other.end <= node.end)));
        message += `{${called}}`;
      }
      const key = keyOf(message);
      moved.push(key);
      const given = Array.from(filled, ([called, value]) => (called === value ? called : `${called}: ${value}`)).join(', ');
      const call = `t(${quoted(`${name}.${key}`)}${given && `, { ${given} }`})`;
      out += code.slice(from, first) + (text.how === 'js' ? call : `{${call}}`);
      from = last;
    }
    return out + code.slice(from, end);
  };
  let next = between(0, code.length, found);
  if (!/import \{[^}]*\bt\b[^}]*\} from '[./]*\/words'/.test(next)) {
    const line = `import { t } from '${file.includes('/') ? '../'.repeat(file.split('/').length - 1) : './'}words';\n`;
    const last = parse(file, next).body.filter((node) => node.type === 'ImportDeclaration').at(-1);
    const at = last ? next.indexOf('\n', last.end) + 1 : 0;
    next = next.slice(0, at) + line + (last ? '' : '\n') + next.slice(at);
  }
  return { code: next, moved };
}

/** Every `t('…')` of a file, with the names of what it fills in. */
export function calls(file, code) {
  const out = [];
  const walk = (node, path) => {
    if (Array.isArray(node)) return node.forEach((one) => one && walk(one, path));
    if (!node || typeof node !== 'object') return;
    if (node.type === 'CallExpression' && node.callee.name === 't') out.push({ key: node.arguments[0]?.value, filled: (node.arguments[1]?.properties ?? []).map((one) => one.key?.name), path });
    const here = node.type ? [...path, node] : path;
    for (const [key, value] of Object.entries(node)) if (key !== 'type' && value && typeof value === 'object') walk(value, here);
  };
  walk(parse(file, code), []);
  return out;
}

if (process.argv[1] === import.meta.filename) {
  const books = readBooks();
  let count = 0;
  const used = new Set();
  for (const file of sources()) {
    const code = read(file);
    const { code: next, moved } = move(file, code, (books[placeOf(file).book] ??= {}));
    count += moved.length;
    if (next !== code) writeFileSync(join(SRC, file), next);
    for (const { key } of calls(file, next)) used.add(key);
  }
  for (const [book, texts] of Object.entries(books)) {
    const kept = Object.entries(texts).filter(([key]) => used.has(`${book}.${key}`)).sort(([a], [b]) => (a < b ? -1 : 1));
    if (kept.length) writeFileSync(join(EN, book + '.json'), JSON.stringify(Object.fromEntries(kept), null, 2) + '\n');
  }
  console.log(`${count} texts moved, ${used.size} in the catalogue`);
}
