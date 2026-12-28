import { embedOf } from '../canvas/embed';
import { count, fileKind, linkOf, mediaId } from './allow';
import { fullLanguage } from './languages';
import { flattenTable } from './html';
import { t } from '../words';

/**
 * Turns what Word, Google Docs, Notion and web pages put on the clipboard into
 * plain, well formed HTML: styles become elements, fake lists become lists,
 * and everything that is only there for the other program goes. What the editor
 * cannot hold is left out afterwards, by the schema.
 */

const JUNK =
  'script,style,noscript,template,meta,link,title,head,svg,math,canvas,object,button,select,textarea,dialog,nav,colgroup,[hidden],[aria-hidden="true"]';
const BLOCK =
  /^(address|article|aside|blockquote|dd|details|div|dl|dt|fieldset|figcaption|figure|footer|form|h[1-6]|header|hr|li|main|ol|p|pre|section|summary|table|tbody|td|tfoot|th|thead|tr|ul)$/;
const MONO = /mono|courier|consolas|menlo|source code/i;

type Style = Record<string, string>;

const all = (root: ParentNode, selector: string) => [...root.querySelectorAll<HTMLElement>(selector)];
const is = (node: Node | null | undefined, tag: string): node is HTMLElement =>
  node?.nodeType === 1 && new RegExp(`^(${tag})$`).test((node as Element).localName);
const isBlock = (node: Node | null) => node?.nodeType === 1 && BLOCK.test((node as Element).localName);
const isBlank = (node: Node) => !node.textContent?.replace(/[\s\u00a0\u200b\ufeff]/g, '') && !(is(node, 'img|video|audio') || (node.nodeType === 1 && (node as Element).querySelector('img,hr,input,iframe,video,audio')));

function styleOf(el: Element): Style {
  const out: Style = {};
  for (const part of (el.getAttribute('data-style') ?? '').split(';')) {
    const at = part.indexOf(':');
    if (at > 0) out[part.slice(0, at).trim().toLowerCase()] = part.slice(at + 1).trim().toLowerCase();
  }
  return out;
}

function unwrap(el: Element) {
  el.replaceWith(...el.childNodes);
}

function rename(el: Element, tag: string): HTMLElement {
  const next = el.ownerDocument.createElement(tag);
  next.append(...el.childNodes);
  el.replaceWith(next);
  return next;
}

/** Put `tag` around the text of `el`: around its lines when it holds blocks. */
function wrapText(el: Element, tag: string) {
  let run: HTMLElement | null = null;
  for (const child of [...el.childNodes]) {
    if (isBlock(child) || (child.nodeType === 1 && [...(child as Element).children].some(isBlock))) {
      run = null;
      wrapText(child as Element, tag);
    } else if (run || !isBlank(child)) {
      if (!run) {
        run = el.ownerDocument.createElement(tag);
        child.before(run);
      }
      run.append(child);
    }
  }
}

const points = (size = '') => (/pt$/.test(size) ? parseFloat(size) : /px$/.test(size) ? parseFloat(size) * 0.75 : 0);

function isMarked(color = '') {
  return color !== '' && !/^(transparent|inherit|initial|unset|none|white|#fff|#ffffff|window|auto|var\(.*)$/.test(color) &&
    !/^rgba?\((255, ?255, ?255|.*, ?0\))/.test(color);
}

/** Bold, italic and the rest, written as styles by Word and Google Docs. */
function stylesToMarks(body: HTMLElement) {
  for (const el of all(body, '[data-style]').reverse()) {
    const s = styleOf(el);
    if (el.closest('pre')) continue;
    const weight = s['font-weight'] ?? '';
    // A document in one <b> that says it is not bold: Google Docs.
    if (is(el, 'b|strong') && /^(normal|[1-4]00)$/.test(weight)) {
      unwrap(el);
      continue;
    }
    if (is(el, 'i|em') && s['font-style'] === 'normal') {
      unwrap(el);
      continue;
    }
    const heading = el.closest('h1,h2,h3,h4,h5,h6,th');
    const line = `${s['text-decoration'] ?? ''} ${s['text-decoration-line'] ?? ''}`;
    if (/^(bold|bolder|[6-9]00)$/.test(weight) && !heading) wrapText(el, 'strong');
    if (/^(italic|oblique)/.test(s['font-style'] ?? '')) wrapText(el, 'em');
    if (line.includes('underline') && !el.closest('a') && !el.querySelector('a')) wrapText(el, 'u');
    if (line.includes('line-through')) wrapText(el, 's');
    if (s['vertical-align'] === 'super') wrapText(el, 'sup');
    if (s['vertical-align'] === 'sub') wrapText(el, 'sub');
    if (is(el, 'span|font') && isMarked(s['background-color'] ?? s.background) && !MONO.test(s['font-family'] ?? '')) wrapText(el, 'mark');
    if (is(el, 'span|font') && MONO.test(s['font-family'] ?? '')) wrapText(el, 'code');
  }
}

type Line = { el: HTMLElement; level: number; ordered: boolean; start: number; list: string };

function marker(text: string): { ordered: boolean; start: number } {
  const label = text.replace(/[\s\u00a0]/g, '');
  const number = /^\(?(\d+)([.)]|$)/.exec(label);
  return { ordered: !!number || /^\(?[a-z]{1,5}[.)]$/i.test(label), start: number ? Number(number[1]) : 1 };
}

/** Lists that Word writes as paragraphs with a level and a typed bullet. */
function wordLine(el: HTMLElement): Line | null {
  const found = /(\S+)\s+level(\d+)/.exec(styleOf(el)['mso-list'] ?? '');
  if (!found) return null;
  const labels = all(el, '[data-style]').filter((s) => styleOf(s)['mso-list'] === 'ignore');
  const text = labels[0]?.textContent ?? '';
  for (const label of labels) label.remove();
  return { el, level: Number(found[2]), list: found[1], ...marker(text) };
}

/** Word for the web gives every item a list of its own, with its level beside it. */
function webLine(li: HTMLElement): Line {
  return {
    el: li,
    level: Number(li.getAttribute('data-aria-level') ?? li.getAttribute('aria-level')) || 1,
    ordered: is(li.parentElement, 'ol'),
    start: Number(li.parentElement?.getAttribute('start')) || 1,
    list: li.getAttribute('data-listid') ?? '',
  };
}

/** Build nested lists from lines that follow each other, before the first of them. */
function buildList(lines: Line[]) {
  const doc = lines[0].el.ownerDocument;
  const open: { list: HTMLElement; level: number; id: string }[] = [];
  const place = doc.createComment('');
  lines[0].el.before(place);
  for (const line of lines) {
    while (open.length > 1 && open[open.length - 1].level > line.level) open.pop();
    let top = open[open.length - 1];
    const tag = line.ordered ? 'ol' : 'ul';
    if (top && top.level >= line.level && (top.list.localName !== tag || (top.id !== line.list && top.level === 1))) {
      open.pop();
      top = open[open.length - 1];
    }
    if (!top || top.level < line.level) {
      const list = doc.createElement(tag);
      if (line.ordered && line.start > 1) list.setAttribute('start', String(line.start));
      const parent = top?.list.lastElementChild;
      if (parent) parent.append(list);
      else place.before(list);
      top = { list, level: line.level, id: line.list };
      open.push(top);
    }
    const li = is(line.el, 'li') ? line.el : doc.createElement('li');
    if (li !== line.el) {
      li.append(...line.el.childNodes);
      line.el.remove();
    }
    top.list.append(li);
  }
  place.remove();
}

const next = (el: Element | null | undefined) => {
  let sibling = el?.nextSibling ?? null;
  while (sibling && sibling.nodeType !== 1 && isBlank(sibling)) sibling = sibling.nextSibling;
  return sibling;
};

function word(body: HTMLElement) {
  // <o:p> and other elements of Office itself.
  for (const el of all(body, '*')) {
    if (el.localName.includes(':')) {
      if (isBlank(el)) el.remove();
      else unwrap(el);
    }
  }
  let run: Line[] = [];
  const flush = () => {
    if (run.length) buildList(run);
    run = [];
  };
  for (const el of all(body, 'p,h1,h2,h3,h4,h5,h6')) {
    const line = wordLine(el);
    if (run.length && (!line || next(run[run.length - 1].el) !== el)) flush();
    if (line) run.push(line);
    else if (/\bMsoTitle\b/.test(el.className)) rename(el, 'h1');
    else if (/\bMso(Intense)?Quote\b/.test(el.className)) {
      const quote = el.ownerDocument.createElement('blockquote');
      el.before(quote);
      quote.append(el);
    }
  }
  flush();
}

function wordOnline(body: HTMLElement) {
  // The mark at the end of every paragraph.
  for (const end of all(body, '.EOP')) end.remove();
  for (const p of all(body, 'p[role="heading"]')) rename(p, `h${count(p.getAttribute('aria-level'), 6) ?? 2}`);
  for (const box of all(body, '.ListContainerWrapper')) unwrap(box);
  let run: Line[] = [];
  let last: Element | null = null;
  const flush = () => {
    if (!run.length) return;
    const old = new Set(run.map((l) => l.el.parentElement));
    const first = run[0].el.parentElement as HTMLElement;
    const place = first.ownerDocument.createElement('div');
    first.before(place);
    place.append(...run.map((l) => l.el));
    for (const list of old) list?.remove();
    buildList(run);
    unwrap(place);
    run = [];
  };
  for (const li of all(body, 'li[data-aria-level]')) {
    // One in another is a real list already.
    if (li.parentElement?.closest('li[data-aria-level]')) continue;
    const list = li.parentElement as Element;
    if (last && last !== list && next(last) !== list) flush();
    run.push(webLine(li));
    last = list;
  }
  flush();
}

/** The address behind a redirect that Google Docs adds. */
function plainHref(href: string): string {
  const found = /^https:\/\/www\.google\.com\/url\?(?:.*&)?q=([^&]+)/.exec(href);
  try {
    return found ? decodeURIComponent(found[1]) : href;
  } catch {
    return href;
  }
}

function tasks(body: HTMLElement, typed: boolean) {
  for (const li of all(body, 'li')) {
    const box = li.querySelector<HTMLElement>('input[type="checkbox"]');
    const own = box?.closest('li') === li ? box : null;
    const state = own ? own.hasAttribute('checked') || own.getAttribute('aria-checked') === 'true' : li.getAttribute('role') === 'checkbox' ? li.getAttribute('aria-checked') === 'true' : null;
    if (state !== null) {
      li.setAttribute('data-checked', String(state));
      own?.remove();
      // Google Docs draws the box as a picture.
      if (!own) li.querySelector('img')?.remove();
      continue;
    }
    if (!typed) continue;
    const walker = li.ownerDocument.createTreeWalker(li, 4);
    let text = walker.nextNode();
    while (text && isBlank(text)) text = walker.nextNode();
    const found = /^\s*\[([ xX]?)\]\s+/.exec(text?.nodeValue ?? '');
    if (text && found) {
      li.setAttribute('data-checked', String(/x/i.test(found[1])));
      text.nodeValue = (text.nodeValue ?? '').slice(found[0].length);
    }
  }
}

function code(body: HTMLElement) {
  for (const pre of all(body, 'pre')) {
    const inner = pre.querySelector('code');
    const names = [inner, pre, pre.parentElement].map((el) => el?.className ?? '').join(' ');
    const language =
      /(?:^|\s)(?:language|lang|highlight-source|brush:)-?\s?([\w+#.-]+)/.exec(names)?.[1] ??
      pre.getAttribute('data-language') ?? pre.getAttribute('lang') ?? '';
    for (const br of all(pre, 'br')) br.replaceWith('\n');
    const next = pre.ownerDocument.createElement('code');
    next.className = language ? `language-${fullLanguage(language)}` : '';
    next.textContent = (pre.textContent ?? '').replace(/\n$/, '');
    pre.replaceChildren(next);
  }
  for (const el of all(body, 'kbd,samp,tt,var')) rename(el, 'code');
}

/** Tables that only lay a page out. */
function tables(body: HTMLElement) {
  for (const table of all(body, 'table').reverse()) {
    const cells = all(table, 'td,th').filter((c) => c.closest('table') === table);
    if (/^(presentation|none)$/.test(table.getAttribute('role') ?? '') || cells.length < 2) flattenTable(table);
  }
}

/** The path of a file that was copied from this site: still the one in the library. */
const local = (src: string) => src.replace(/^https?:\/\/[^/]+(?=\/media\/)/, (origin) => (origin === location.origin ? '' : origin));

function files(body: HTMLElement) {
  for (const el of all(body, 'video[src],audio[src],source[src]')) el.setAttribute('src', local(el.getAttribute('src') ?? ''));
  // The type of a file is written beside its name on a published page.
  for (const a of all(body, t('richtext.paste.figure_a'))) {
    const src = local(a.getAttribute('href') ?? '');
    if (!fileKind(src.split(/[?#]/)[0])) continue;
    a.setAttribute('href', src);
    a.querySelector('span+small')?.remove();
  }
}

function pictures(body: HTMLElement, files: PastedImage[], rtf: string) {
  const drawn = rtfImages(rtf);
  for (const img of all(body, 'img')) {
    let src = img.getAttribute('src') ?? '';
    if (!/^(https?|data|file|blob|\/)/.test(src)) src = img.getAttribute('data-src') ?? src;
    const small = (name: string) => /^[0-2](px)?$/.test(img.getAttribute(name) ?? '');
    if (!src || small('width') || small('height')) {
      img.remove();
      continue;
    }
    // Copied from this site: still the file in the library.
    if (mediaId(local(src))) {
      img.setAttribute('src', local(src));
      continue;
    }
    const alt = img.getAttribute('alt') ?? '';
    const data = /^data:(image\/[\w+.-]+)[^,]*;base64,(.+)$/s.exec(src);
    const picture = data ? { type: data[1], base64: data[2] } : /^file:/.test(src) ? drawn.shift() : undefined;
    if (picture) {
      files.push({ ...picture, alt });
      img.setAttribute('data-upload', String(files.length - 1));
      img.removeAttribute('src');
    } else if (!/^https?:/.test(src)) {
      img.remove();
    }
  }
}

/** A picture alone in its line is a figure, not text. */
function figures(body: HTMLElement) {
  for (const img of all(body, 'img')) {
    if (img.closest('figure')) continue;
    let top: HTMLElement = img;
    const alone = (el: HTMLElement) => [...el.childNodes].every((node) => node.contains(img) || (isBlank(node) && !is(node, 'br')));
    while (top.parentElement && top.parentElement !== body && !/^(li|td|th|blockquote)$/.test(top.parentElement.localName) && alone(top.parentElement)) {
      top = top.parentElement;
    }
    // Between words it stays where it is.
    const { parentElement: line } = top;
    if (top === img && line !== body && (!isBlock(line) || is(line, 'p|h[1-6]'))) continue;
    const figure = body.ownerDocument.createElement('figure');
    top.before(figure);
    const link = img.closest('a');
    figure.append(link && top.contains(link) ? link : img);
    if (top !== figure.firstChild) top.remove();
  }
}

/** Pictures in the RTF that Word puts beside its HTML, in order. */
function rtfImages(rtf: string): { type: string; base64: string }[] {
  const out: { type: string; base64: string }[] = [];
  for (const [, kind, hex] of rtf.matchAll(/\\(png|jpeg)blip(?:\\[a-z]+-?\d* ?|\{\\\*\\blipuid[^}]*\}|\s)*([0-9a-f\s]{32,})\}/g)) {
    const bytes = hex.replace(/\s/g, '').match(/../g) ?? [];
    let binary = '';
    for (const b of bytes) binary += String.fromCharCode(parseInt(b, 16));
    out.push({ type: `image/${kind}`, base64: btoa(binary) });
  }
  return out;
}

function lists(body: HTMLElement) {
  for (const list of all(body, 'ul,ol')) {
    // A list directly in a list belongs to the item before it.
    if (is(list.parentElement, 'ul|ol')) {
      const before = list.previousElementSibling;
      if (is(before, 'li')) before.append(list);
      else {
        const li = body.ownerDocument.createElement('li');
        list.before(li);
        li.append(list);
      }
    }
  }
}

function headings(body: HTMLElement) {
  for (const p of all(body, 'p')) {
    // The title of a Google document is a paragraph in large type.
    const spans = all(p, '[data-style]');
    const large = spans.length > 0 && spans.every((s) => isBlank(s) || points(styleOf(s)['font-size']) >= 20);
    if (large && !p.closest('li,td,th,blockquote') && !isBlank(p)) rename(p, 'h1');
  }
  // One title keeps its place above the rest. More of them move everything down.
  if (all(body, 'h1').length < 2) return;
  for (const h of all(body, 'h1,h2,h3,h4,h5')) rename(h, `h${Number(h.localName[1]) + 1}`);
}

export type PastedImage = { type: string; base64: string; alt: string };

export function cleanHtml(html: string, rtf = ''): { html: string; images: PastedImage[] } {
  const images: PastedImage[] = [];
  // Copied in this editor, or one like it: nothing to clean.
  if (/\bdata-pm-slice=/.test(html)) return { html, images };
  // Under another name, so the page's content policy has nothing to refuse.
  const quiet = html.replace(/<[a-z][^>]*>/gi, (tag) => tag.replace(/(\s)style(\s*=)/gi, '$1data-style$2'));
  const { body } = new DOMParser().parseFromString(quiet, 'text/html');
  const isWord = /urn:schemas-microsoft-com:office|class="?Mso|mso-list/i.test(html);
  const comments = body.ownerDocument.createTreeWalker(body, 128);
  while (comments.nextNode()) (comments.currentNode as Comment).data = '';
  for (const el of all(body, JUNK)) el.remove();
  for (const el of all(body, '[data-style]')) {
    const s = styleOf(el);
    if (s.display === 'none' || s['mso-hide'] === 'all') el.remove();
  }
  for (const picture of all(body, 'picture')) unwrap(picture);
  for (const frame of all(body, 'iframe')) {
    const src = frame.getAttribute('src') ?? '';
    if (!embedOf(src)) continue;
    const figure = body.ownerDocument.createElement('figure');
    figure.setAttribute('data-embed', src);
    frame.replaceWith(figure);
  }
  for (const a of all(body, 'a')) {
    const href = linkOf(plainHref(a.getAttribute('href') ?? ''));
    for (const { name } of [...a.attributes]) a.removeAttribute(name);
    // Word marks places with empty links.
    if (href && !/^#(_|cite|fn)/.test(href)) a.setAttribute('href', href);
    else unwrap(a);
  }
  code(body);
  if (isWord) word(body);
  if (body.querySelector('.OutlineElement')) wordOnline(body);
  tasks(body, /notionvc/.test(html));
  pictures(body, images, rtf);
  files(body);
  figures(body);
  tables(body);
  headings(body);
  stylesToMarks(body);
  lists(body);
  // Notion writes its callouts like this.
  for (const el of all(body, 'aside:not([data-tone])')) el.setAttribute('data-tone', 'note');
  for (const el of all(body, 'dt')) wrapText(el, 'strong');
  // Empty lines are how other programs make space.
  for (const el of all(body, 'p,div,h1,h2,h3,h4,h5,h6').reverse()) {
    if (isBlank(el) && !el.querySelector('figure') && !el.closest('td,th,li,pre')) el.remove();
  }
  for (const br of all(body, 'br')) {
    const alone = br.parentElement === body || [...(br.parentElement?.children ?? [])].some((c) => isBlock(c));
    if (alone && !br.closest('p,li,td,th,pre,h1,h2,h3,h4,h5,h6')) br.remove();
  }
  for (const el of all(body, '*')) {
    for (const { name } of [...el.attributes]) {
      if (/^(data-style|id|dir|lang|align|valign|on.*)$/.test(name) || (name === 'class' && !is(el, 'code'))) el.removeAttribute(name);
    }
  }
  return { html: body.innerHTML, images };
}

/** Whether plain text was written as Markdown, rather than only looking a little like it. */
export function looksLikeMarkdown(text: string): boolean {
  const signs = [
    /^#{1,6} \S/m,
    /^```/m,
    /^\s*[-*+] \[[ xX]\] \S/m,
    /^\|.+\|\s*\n\|[\s:|-]+\|/m,
    /(^|\s)\*\*\S[^\n]*?\*\*/,
    /\[[^\]\n]+\]\((https?:|\/|#|mailto:)[^)\s]*\)/,
    /^(\s*[-*+] \S.*\n){2,}/m,
    /^(\s*\d+[.)] \S.*\n){2,}/m,
    /^> \S/m,
  ];
  return signs.some((sign) => sign.test(`${text}\n`));
}
