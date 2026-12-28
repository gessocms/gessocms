import { DOMParser as Reader, Fragment, type Mark, type Node } from 'prosemirror-model';
import { EditorState } from 'prosemirror-state';
import { fixTables } from 'prosemirror-tables';
import { fileKind, mediaId } from './allow';
import { schema } from './schema';

const reader = Reader.fromSchema(schema);

/** Give every row of a table the same number of cells. One repair can call for the next. */
function repair(doc: Node): Node {
  for (let i = 0; i < 20; i++) {
    const fixed = fixTables(EditorState.create({ doc }));
    if (!fixed) break;
    doc = fixed.doc;
  }
  return doc;
}

/** Put what the cells hold, one after the other, in place of a table. */
export function flattenTable(table: Element) {
  const box = table.ownerDocument.createElement('div');
  for (const cell of table.querySelectorAll('td,th')) {
    if (cell.closest('table') !== table) continue;
    const line = table.ownerDocument.createElement('div');
    line.append(...cell.childNodes);
    box.append(line);
  }
  table.replaceWith(box);
}

/**
 * Text that folds out begins with one line that is always there, and only it has one. A heading
 * in that line is its words.
 */
export function foldOuts(body: HTMLElement) {
  const make = (tag: string, from?: Element) => {
    const el = body.ownerDocument.createElement(tag);
    if (from) {
      el.append(...from.childNodes);
      from.replaceWith(el);
    }
    return el;
  };
  for (const line of body.querySelectorAll('summary')) {
    const first = line.parentElement?.localName === 'details' && line.parentElement.querySelector(':scope > summary') === line;
    if (!first) make('p', line);
    else for (const block of line.querySelectorAll('p,h1,h2,h3,h4,h5,h6')) block.replaceWith(...block.childNodes, ' ');
  }
  for (const details of body.querySelectorAll('details')) details.prepend(details.querySelector(':scope > summary') ?? make('summary'));
}

/** The document for saved HTML. Anything the editor cannot hold is left out. */
export function parse(html: string): Node {
  // The document is inert: nothing in it runs or loads.
  const { body } = new DOMParser().parseFromString(html, 'text/html');
  // The innermost first. A table has no tables inside, at any depth.
  for (const table of [...body.querySelectorAll('table table')].reverse()) flattenTable(table);
  foldOuts(body);
  return repair(reader.parse(body));
}

const text = (s: string) =>
  s.replace(/[&<>\u00a0]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c] ?? '&nbsp;');
const quoted = (s: string) => text(s).replace(/"/g, '&quot;').replace(/'/g, '&#39;');

/** Attributes in the order the server writes them. Empty ones are left out. */
function open(tag: string, attrs: [string, unknown][] = []): string {
  const written = attrs.filter(([, v]) => v !== null && v !== undefined && v !== '');
  return `<${tag}${written.map(([k, v]) => ` ${k}="${quoted(String(v))}"`).join('')}>`;
}

const link = ({ attrs }: { attrs: Node['attrs'] }) =>
  open('a', [['href', attrs.href], ['rel', attrs.rel], ['target', attrs.target]]);
const img = ({ attrs }: Node) =>
  `<img src="${quoted(attrs.src)}" alt="${quoted(attrs.alt)}"${open('', [['width', attrs.width], ['height', attrs.height]]).slice(1, -1)}>`;

const TAGS: Record<string, string> = {
  strong: 'strong',
  em: 'em',
  underline: 'u',
  strike: 's',
  highlight: 'mark',
  sub: 'sub',
  sup: 'sup',
  code: 'code',
};

/** Spaces a browser would not show are not content: doubled ones, and those at either end. */
function runs(parent: Node): { node: Node; text: string }[] {
  const out: { node: Node; text: string }[] = [];
  let skip = true;
  parent.forEach((node) => {
    let words = (node.text ?? '').replace(/[ \t\r\n\f]+/g, ' ');
    if (skip && words.startsWith(' ')) words = words.slice(1);
    if (node.isText && !words) return;
    skip = node.isText ? words.endsWith(' ') : node.type.name === 'hard_break';
    out.push({ node, text: words });
  });
  const last = out[out.length - 1];
  if (last?.text.endsWith(' ')) last.text = last.text.slice(0, -1);
  return last?.node.isText && !last.text ? out.slice(0, -1) : out;
}

function inline(parent: Node): string {
  let out = '';
  let active: readonly Mark[] = [];
  const close = (keep: number) => {
    for (const mark of active.slice(keep).reverse()) out += `</${TAGS[mark.type.name] ?? 'a'}>`;
    active = active.slice(0, keep);
  };
  for (const { node, text: words } of runs(parent)) {
    let same = 0;
    while (same < active.length && same < node.marks.length && active[same].eq(node.marks[same])) same++;
    close(same);
    for (const mark of node.marks.slice(same)) out += mark.type.name === 'link' ? link(mark) : `<${TAGS[mark.type.name]}>`;
    active = node.marks;
    out += node.isText ? text(words) : node.type.name === 'image' ? img(node) : '<br>';
  }
  close(0);
  return out;
}

/** Whether what a figure is about is in the library. */
const inLibrary = ({ type, attrs }: Node) =>
  type.name === 'figure' ? !!mediaId(attrs.src)
    : type.name !== 'file' ? false
    : attrs.kind === 'file' ? !!attrs.name.trim() && !!fileKind(attrs.src.split(/[?#]/)[0]) : fileKind(attrs.src) === attrs.kind;

/** Blocks that are saved. Of a picture or a file that is not in the library, only the caption is. */
const saved = (parent: Node): Node[] =>
  parent.content.content.flatMap((node) => {
    if (node.type.name === 'button') return node.textContent.trim() ? [node] : [];
    if (node.type.name === 'gallery') {
      if (node.content.content.every(inLibrary)) return [node];
      const kept = saved(node);
      const figures = kept.filter(inLibrary);
      return [...(figures.length ? [node.copy(Fragment.from(figures))] : []), ...kept.filter((one) => !figures.includes(one))];
    }
    if (!['figure', 'file'].includes(node.type.name) || inLibrary(node)) return [node];
    return inline(node) ? [schema.nodes.paragraph.create(null, node.content)] : [];
  });
const blocks = (nodes: Node[]) => nodes.map(block).join('');
const isParagraph = (node: Node | undefined) => node?.type.name === 'paragraph';
const isList = (node: Node) => /_list$/.test(node.type.name);

/** One line, and the lists under it, need no paragraph around the line. */
function item(node: Node): string {
  const [first, ...rest] = saved(node);
  if (!first) return '';
  return isParagraph(first) && rest.every(isList) ? inline(first) + blocks(rest) : blocks([first, ...rest]);
}

type Cell = { cell: Node; rowspan: number };

/** Rows with cells of their own. A row that other cells cover completely is not one. */
function tableRows(node: Node): Cell[][] {
  const rows = node.content.content.map((r) => r.content.content.map((cell) => ({ cell, rowspan: cell.attrs.rowspan as number })));
  rows.forEach((own, i) => {
    if (own.length) return;
    rows.slice(0, i).forEach((above, j) => {
      for (const c of above) if (j + c.cell.attrs.rowspan > i) c.rowspan--;
    });
  });
  return rows.filter((own) => own.length);
}

function row(cells: Cell[]): string {
  let out = '<tr>';
  cells.forEach(({ cell, rowspan }) => {
    const tag = cell.type.name === 'table_header' ? 'th' : 'td';
    const span = (n: number) => (n > 1 ? n : null);
    out += open(tag, [['colspan', span(cell.attrs.colspan)], ['rowspan', span(rowspan)]]);
    const inside = saved(cell);
    out += inside.length === 1 && isParagraph(inside[0]) ? inline(inside[0]) : blocks(inside);
    out += `</${tag}>`;
  });
  return `${out}</tr>`;
}

/** Heading rows at the top become the table head, unless a cell reaches out of them. */
function table(node: Node): string {
  const rows = tableRows(node);
  let head = rows.findIndex((r) => r.some(({ cell }) => cell.type.name !== 'table_header'));
  if (head < 0) head = Math.min(1, rows.length - 1);
  if (rows.slice(0, head).some((r, i) => r.some((c) => i + c.rowspan > head))) head = 0;
  const part = (tag: string, list: Cell[][]) => (list.length ? `<${tag}>${list.map(row).join('')}</${tag}>` : '');
  return `<table>${part('thead', rows.slice(0, head))}${part('tbody', rows.slice(head))}</table>`;
}

function figure(node: Node, size = node.attrs.size): string {
  const { href, url } = node.attrs;
  const words = inline(node);
  const caption = words && `<figcaption>${words}</figcaption>`;
  if (url) return `${open('figure', [['data-embed', url], ['data-size', size]])}${caption}</figure>`;
  if (node.type.name === 'file') {
    const { kind, src, name, width, height } = node.attrs;
    const file = kind === 'file' ? `${open('a', [['href', src]])}${text(name)}</a>`
      : `${open(kind, [['src', src], ['aria-label', name], ['width', width], ['height', height]])}</${kind}>`;
    return `${open('figure', [['data-size', size]])}${file}${caption}</figure>`;
  }
  const picture = href ? `${link(node)}${img(node)}</a>` : img(node);
  return `${open('figure', [['data-size', size]])}${picture}${caption}</figure>`;
}

function block(node: Node): string {
  const { attrs } = node;
  switch (node.type.name) {
    case 'paragraph':
      return `<p>${inline(node)}</p>`;
    case 'heading':
      return `<h${attrs.level}>${inline(node)}</h${attrs.level}>`;
    case 'blockquote':
      return `<blockquote>${blocks(saved(node)) || '<p></p>'}</blockquote>`;
    case 'callout':
      return `${open('aside', [['data-tone', attrs.tone]])}${blocks(saved(node)) || '<p></p>'}</aside>`;
    case 'details':
      return `<details>${blocks(saved(node))}${saved(node).length > 1 ? '' : '<p></p>'}</details>`;
    case 'summary':
      return `<summary>${inline(node)}</summary>`;
    case 'button':
      return `${open('p', [['data-button', attrs.look]])}${link(node)}${inline(node)}</a></p>`;
    case 'gallery':
      return `${open('ul', [['data-gallery', attrs.columns]])}${node.content.content.map((one) => `<li>${figure(one, null)}</li>`).join('')}</ul>`;
    case 'code_block':
      return `<pre>${open('code', [['class', attrs.language && `language-${attrs.language}`]])}${text(node.textContent)}</code></pre>`;
    case 'bullet_list':
      return `<ul>${blocks(saved(node))}</ul>`;
    case 'ordered_list':
      return `${open('ol', [['start', attrs.start === 1 ? null : attrs.start]])}${blocks(saved(node))}</ol>`;
    case 'list_item':
      return `${open('li', [['data-checked', attrs.checked]])}${item(node)}</li>`;
    case 'figure':
    case 'file':
    case 'embed':
      return figure(node);
    case 'horizontal_rule':
      return '<hr>';
    case 'table':
      return table(node);
    default:
      return '';
  }
}

const written = new WeakMap<Node, string>();

/** The HTML to save. Empty lines at the end are not content. */
export function serialize(doc: Node): string {
  // Blocks that did not change are not written again, so typing in a long text stays quick.
  const out = saved(doc).map((node) => {
    const known = written.get(node) ?? block(node);
    written.set(node, known);
    return known;
  });
  while (out.length && out[out.length - 1] === '<p></p>') out.pop();
  return out.join('');
}
