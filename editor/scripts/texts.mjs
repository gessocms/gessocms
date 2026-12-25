/**
 * Finds the texts that people read in the source of the editor. words.mjs moves
 * them into the catalogue, and checks/words.test.mjs refuses new ones.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseSync } from 'vite';
import { MOVED, SETTINGS_SCREENS, SITE_SCREENS } from '../src/pages/tabs.ts';

export const ROOT = join(import.meta.dirname, '..');
export const SRC = join(ROOT, 'src');

/** Not part of what people see: tests, the stand-in server, the gallery of parts, and the catalogue. */
const SKIP = /\.test\.tsx?$|\.d\.ts$|(^|\/)(client\.mock|fixtures|gallery)\.tsx?$|^words\//;
export const sources = () => readdirSync(SRC, { recursive: true }).filter((file) => /\.tsx?$/.test(file) && !SKIP.test(file)).sort();

/** Attributes and properties that hold words. The others hold names, addresses and settings. */
const SAID = /^(label|title|placeholder|alt|help|hint|error|message|about|detail|details|text|caption|empty|description|desc|summary|heading|intro|note|action|confirm|busy|done|question|reason|what|why|said|name|aria-(label|description|valuetext|roledescription|placeholder))$/;
/** Of those, the ones that hold other things as well. A single word there is no text, unless it is written like one. */
const NEVER = /^(class|className|id|key|role|type|kind|href|src|rel|target|name|method|d|viewBox|style|for|htmlFor|value|pattern|accept|inputMode|autocomplete|autoComplete|data-(?!label$|kind$|note$).*|path|icon|slug|url|sandbox|srcset|as|part|slot|fill|stroke|transform|step|enterkeyhint|enterKeyHint|spellcheck|autocapitalize|event|tab|keys|group|excludes|content|marks|chain|combo|run|font)$/;
/** Calls whose words nobody reads: they look something up, or compare. */
const LOOKUP = /^(querySelector|querySelectorAll|closest|matches|getItem|setItem|removeItem|addEventListener|removeEventListener|createElement|setAttribute|getAttribute|removeAttribute|hasAttribute|toggleAttribute|setProperty|getPropertyValue|removeProperty|includes|startsWith|endsWith|indexOf|split|has|get|getElementById|import|execCommand|supports|matchMedia|getContext|RegExp|warn|debug|info|dispatchEvent|Event|CustomEvent|request|call|fetch|post|cssText|replaceSync|insertRule|Intl|formatToParts|createHTMLDocument|parseFromString|createContextualFragment|append|getData|setData|css|h)$/;

/**
 * Names of screens and panels, which the code hands on and compares. What people
 * read for them is in pages/settingsTabs.ts and pages/entry.tsx.
 */
const NAMES = new Set([...SITE_SCREENS, ...SETTINGS_SCREENS, ...Object.keys(MOVED), 'Layers', 'Canvas', 'Inspector', 'Page content']);

/** What stands between the tags as it is, or one or another of it. */
const THROUGH = new Set(['ConditionalExpression', 'LogicalExpression', 'TemplateLiteral', 'BinaryExpression', 'ParenthesizedExpression']);

/** An address, a permission, an option or a tag: the same in every language. */
const CODE = /^(https?:\/\/\S*|\/\S*|[a-z]+:[a-z]+|--[\w-]+|<.*>)$/;
const isWord = (text) => /\p{L}{2}/u.test(text) && !CODE.test(text.trim());
/** Written like a sentence or a label: a capital letter first, or words with a space that are no code. */
function reads(text) {
  const bare = text.trim();
  if (!isWord(bare)) return false;
  if (/^[\d.]+(px|fr|em|rem|%)(\s|$)|^(Mod|Ctrl|Shift|Alt)-|\b\d*fr\b|, (serif|sans-serif|monospace)$/.test(bare)) return false; // Measures, fonts and keys.
  if (/^(https?:|\/|\.\/|#|data:|\.[a-z]|--|@|\[|<)/.test(bare) || /[{};=]|=>|::|^var\(|^calc\(|px\b.*[;)]|\b(rgba?|minmax|repeat|translate|linear-gradient)\(|^all \d+ms /.test(bare)) return false;
  if (/^[A-Z][a-z]+(?:[A-Z][a-z]*)+$/.test(bare)) return false; // ArrowDown
  if (/^[A-Z][\p{Ll}’']+\S*$/u.test(bare) || /^\([\p{Ll} ]+\)$/u.test(bare)) return true; // “(draft)” after a title
  return /\p{L}[\p{L}’']*[,.:;!?]?\s+([·&–—]\s+)?[\p{L}\d“"(‘’{]/u.test(bare);
}

const child = (node) => Object.entries(node).filter(([key, value]) => key !== 'type' && value && typeof value === 'object');
const nameOf = (node) => node?.name?.name ?? node?.name ?? node?.property?.name ?? node?.value ?? '';

export function parse(file, code) {
  const { program, errors } = parseSync(file, code);
  if (errors.length) throw new Error(`${file}: ${errors[0].message}`);
  return program;
}

/** Elements that stand inside a sentence. */
const INLINE = new Set(['strong', 'em', 'b', 'i', 'code', 'a', 'span', 'time', 'kbd', 'small', 'br', 'Button', 'button', 'Icon', 'abbr', 'mark']);
const inline = (node) => node.type === 'JSXElement' && INLINE.has(nameOf(node.openingElement.name).toString());

const ENTITIES = { '&amp;': '&', '&lt;': '<', '&gt;': '>', '&quot;': '"', '&nbsp;': '\u00a0' };
const plain = (text) => text.replace(/&\w+;/g, (entity) => ENTITIES[entity] ?? unknown(entity));
const unknown = (entity) => {
  throw new Error(`write the letter itself instead of ${entity}`);
};

/** As JSX joins the lines of a text. */
export function jsxText(source) {
  const value = plain(source);
  if (!value.includes('\n')) return value;
  const lines = value.split(/\r?\n/);
  let last = 0;
  lines.forEach((line, at) => /[^ \t]/.test(line) && (last = at));
  return lines
    .map((line, at) => {
      let out = line.replace(/\t/g, ' ');
      if (at) out = out.replace(/^ +/, '');
      if (at !== lines.length - 1) out = out.replace(/ +$/, '');
      return out && at !== last ? out + ' ' : out;
    })
    .join('');
}

/**
 * Every text of a file: `{start, end, how, parts, context}`. `parts` are strings,
 * and nodes for what is filled in. `how` says what stands there now: `jsx` for
 * children of an element, `attr` for the value of an attribute, `js` for the rest.
 */
export function texts(file, code) {
  const found = [];
  const add = (node, how, parts, context) => found.push({ start: node.start, end: node.end, how, parts, context });
  const said = (path, text) => {
    // The nearest thing with a name says what a text is for.
    for (let at = path.length - 1; at >= 0; at--) {
      const { node, key } = path[at];
      switch (node.type) {
        case 'JSXAttribute': {
          const name = nameOf(node.name);
          return { place: 'attr', name, element: nameOf(path[at - 1]?.node.name) };
        }
        case 'JSXExpressionContainer': {
          const up = path[at - 1]?.node;
          if (up?.type === 'JSXElement' || up?.type === 'JSXFragment') return { place: 'child', name: '', element: elementOf(path, at - 1), direct: path.slice(at + 1).every((step) => THROUGH.has(step.node.type)) };
          break;
        }
        case 'Property':
          if (key === 'value') return { place: 'prop', name: String(node.key.name ?? node.key.value ?? ''), constant: nameOf(path.slice(0, at).findLast((step) => step.node.type === 'VariableDeclarator')?.node.id), listed: path.slice(at + 1).some((step) => step.node.type === 'ArrayExpression') };
          return { place: 'key', name: '' };
        case 'CallExpression':
        case 'NewExpression':
          if (key === 'arguments' && nameOf(node.callee) === 'setAttribute' && node.arguments[0].type === 'Literal' && text !== node.arguments[0]) return { place: 'attr', name: node.arguments[0].value };
          if (key === 'arguments') return { place: 'call', name: nameOf(node.callee) };
          break;
        case 'BinaryExpression':
          if (/^(===?|!==?|in|instanceof)$/.test(node.operator)) return { place: 'compare', name: '' };
          break;
        case 'SwitchCase':
          if (key === 'test') return { place: 'compare', name: '' };
          break;
        case 'MemberExpression':
          if (key === 'property') return { place: 'compare', name: '' };
          break;
        case 'VariableDeclarator':
          return { place: 'var', name: nameOf(node.id) };
        case 'AssignmentExpression':
          return { place: 'var', name: nameOf(node.left), within: path.slice(at + 1).some((step) => step.node.type === 'TemplateLiteral') };
        case 'AssignmentPattern':
          return { place: 'attr', name: nameOf(node.left) };
        case 'ReturnStatement':
        case 'ArrowFunctionExpression':
          return { place: 'return', name: '' };
      }
    }
    return { place: 'top', name: '' };
  };
  const elementOf = (path, at) => {
    for (; at >= 0; at--) if (path[at].node.type === 'JSXElement') return nameOf(path[at].node.openingElement.name);
    return '';
  };
  const isText = (text, context) => {
    const { place, name } = context;
    if (!isWord(text) || place === 'compare' || place === 'key') return false;
    if (NAMES.has(text) && !context.within && (/^(call|return|var|top)$/.test(place) || (place === 'child' && !context.direct) || /^(SECTIONS|MOVED)$/.test(context.constant) || context.listed)) return false;
    if (name === 'Error' && /^\p{Ll}/u.test(text)) return false; // For whoever reads the code.
    if (place === 'child') return context.direct || reads(text);
    if (/^(name|value|step)$/.test(name) && place !== 'call' && /^\p{Lu}\S* \S|^(\S+ ){2}/u.test(text)) return reads(text);
    if (place === 'prop' && /^(label|noun|doing|done)$/.test(name) && /^\p{Ll}+([ -]\p{Ll}+)*$/u.test(text)) return true; // One word of a list, or in a sentence.
    if (place === 'prop' && /^(LABELS|OWN|DONE|COMPARED|PAGE_FIELDS)$/.test(context.constant)) return true;
    if (place === 'prop' && /^(url|href|src|style|slug|path|tab|content|keys)$/.test(name) && /^\p{Lu}\p{Ll}+( |$)/u.test(text)) return reads(text); // What a table calls them.
    if (place !== 'call' && NEVER.test(name) && !(name === 'name' && (place === 'prop' || /^[A-Z]/.test(context.element ?? '')))) return false;
    if (place === 'call' && LOOKUP.test(name)) return false;
    if (place === 'attr' && /^aria-(label|description|valuetext)$|^(title|placeholder|alt|label|help)$/.test(name)) return true;
    return reads(text);
  };
  /** `${n} ${n === 1 ? 'page' : 'pages'} left`, `count(n, 'page')`: a word in another text, or one that follows a number. */
  const partOfSentence = (path) => {
    let at = path.length - 1;
    const up = path[at];
    if (up?.node.type === 'CallExpression') return up.key === 'arguments' && nameOf(up.node.callee) === 'count';
    let counted = false;
    for (; at >= 0 && path[at].node.type === 'ConditionalExpression' && path[at].key !== 'test'; at--) counted ||= /^[=!]==\s*1$/.test(code.slice(path[at].node.test.left?.end, path[at].node.test.end).trim());
    return counted || (path[at]?.node.type === 'TemplateLiteral' && path[at].node.quasis.some((quasi) => reads(`5${quasi.value.cooked}5`)));
  };
  const walk = (node, path) => {
    if (Array.isArray(node)) return node.forEach((one) => one && walk(one, path));
    if (!node.type) return;
    if (/^TS(Type|Interface|Literal|Union|EnumDecl|Module|Array|Tuple|Mapped|Index|Conditional|TemplateLiteralType)/.test(node.type) || node.type === 'ImportDeclaration' || node.type === 'ExportAllDeclaration') return;
    if (node.type === 'ExportNamedDeclaration' && node.source) return;
    if (node.type === 'TaggedTemplateExpression') return walk(node.quasi.expressions, [...path, { node, key: 'quasi' }]);
    // Taken care of already: the catalogue itself.
    if (node.type === 'CallExpression' && node.callee.name === 't') return node.arguments[1] && walk(node.arguments[1], []);
    if (node.type === 'Literal') {
      if (typeof node.value === 'string') {
        const context = said(path, node);
        const up = path.at(-1)?.node;
        if (isText(node.value, context) || (isWord(node.value) && !NEVER.test(context.name) && partOfSentence(path))) add(node, up?.type === 'JSXAttribute' ? 'attr' : 'js', [node.value], context);
      }
      return;
    }
    if (node.type === 'TemplateLiteral') {
      const parts = node.quasis.flatMap((quasi, at) => [quasi.value.cooked, node.expressions[at]]).filter((part) => part && part !== '');
      const context = said(path, node);
      const words = parts.map((part) => (typeof part === 'string' ? part : '5')).join('');
      if (parts.some((part) => typeof part === 'string' && isWord(part)) && (isText(words, context) || (/^5 \p{Ll}{2,}( 5)?$/u.test(words) && !NEVER.test(context.name) && !/^(compare|key)$/.test(context.place))) && /[\p{L}]{2}[\s,.:;!?…]|[\s“]\p{L}{2}|^\p{Lu}/u.test(words)) add(node, 'js', parts, context);
      return walk(node.expressions, [...path, { node, key: 'expressions' }]);
    }
    if (node.type === 'JSXElement' || node.type === 'JSXFragment') {
      if (node.openingElement) walk(node.openingElement, [...path, { node, key: 'openingElement' }]);
      const here = [...path, { node, key: 'children' }];
      const element = elementOf(here, here.length - 1);
      children(node.children, element);
      for (const one of node.children) if (one.type !== 'JSXText') walk(one, here);
      return;
    }
    for (const [key, value] of child(node)) walk(value, [...path, { node, key }]);
  };
  /** One message for each run of text, with what stands inside the sentence filled in. */
  const children = (nodes, element) => {
    let run = [];
    const flush = () => {
      const edge = (node) => node.type !== 'JSXText' && !counts(node);
      const blank = (node) => (node.type === 'JSXText' ? !jsxText(node.value).trim() : node.expression?.type === 'Literal' && !String(node.expression.value).trim());
      while (run.length && (edge(run[0]) || blank(run[0]))) run.shift();
      while (run.length && (edge(run.at(-1)) || blank(run.at(-1)))) run.pop();
      if (run.some((node) => node.type === 'JSXText' && isWord(jsxText(node.value)))) {
        const parts = run.flatMap((node) => (node.type === 'JSXText' ? jsxText(node.value) : node.type === 'JSXExpressionContainer' && node.expression.type === 'Literal' && typeof node.expression.value === 'string' ? node.expression.value : node)).filter((part) => part !== '');
        found.push({ start: run[0].start, end: run.at(-1).end, how: 'jsx', parts, context: { place: 'child', name: '', element } });
      }
      run = [];
    };
    for (const node of nodes) {
      const fits = node.type === 'JSXText' || (node.type === 'JSXExpressionContainer' && node.expression.type !== 'JSXEmptyExpression') || inline(node);
      if (fits) run.push(node);
      else flush();
    }
    flush();
  };
  /** Says something by itself, so it belongs to the sentence it starts or ends. */
  const counts = (node) => node.type === 'JSXExpressionContainer' && !/^(JSX|LogicalExpression|ConditionalExpression)/.test(node.expression.type) && !/<[A-Za-z]|children/.test(code.slice(node.start, node.end));
  walk(parse(file, code), []);
  return found;
}

export const read = (file) => readFileSync(join(SRC, file), 'utf8');

if (process.argv[1] === import.meta.filename) {
  let n = 0;
  for (const file of sources()) {
    const code = read(file);
    for (const { parts, how, context } of texts(file, code)) {
      n++;
      console.log([file, how, context.place, context.name || context.element || '', parts.map((part) => (typeof part === 'string' ? part : `{${code.slice(part.start, part.end).replace(/\s+/g, ' ').slice(0, 40)}}`)).join('')].join(' | '));
    }
  }
  console.log(n);
}
