import { Schema, type Attrs, type DOMOutputSpec, type MarkSpec, type Node, type NodeSpec } from 'prosemirror-model';
import { tableNodes } from 'prosemirror-tables';
import { count, embedUrl, fileKind, languageOf, linkOf, LOOKS, mediaId, relOf, SIZES, TONES } from './allow';
import { t } from '../words';

/**
 * The document the editor works on. `toDOM` writes the stored form of every
 * element; `html.ts` turns it into the string that is saved.
 */

const attr = (el: HTMLElement, name: string) => el.getAttribute(name);

const sizeOf = (el: HTMLElement) => {
  const size = attr(el, 'data-size');
  return size && SIZES.includes(size) ? size : null;
};

export function linkAttrs(el: HTMLElement | null): { href: string | null; rel: string | null; target: string | null } {
  const href = linkOf(el?.getAttribute('href'));
  if (!el || !href) return { href: null, rel: null, target: null };
  const target = attr(el, 'target')?.toLowerCase() === '_blank' ? '_blank' : null;
  return { href, target, rel: relOf(`${attr(el, 'rel') ?? ''}${target ? ' noopener' : ''}`) };
}

function imageAttrs(img: Element | null) {
  const src = img?.getAttribute('src') ?? '';
  if (!img || !mediaId(src)) return null;
  return {
    src,
    alt: img.getAttribute('alt') ?? '',
    width: count(img.getAttribute('width'), 20_000),
    height: count(img.getAttribute('height'), 20_000),
  };
}

const imageSpec = { src: {}, alt: { default: '' }, width: { default: null }, height: { default: null } };
const imageDom = ({ src, alt, width, height }: Attrs): DOMOutputSpec => ['img', { src, alt, width, height }];
const linkDom = ({ href, rel, target }: Attrs) => ({ href, rel, target });

const cell = {
  content: 'flow+',
  attrs: { colspan: { default: 1 }, rowspan: { default: 1 }, colwidth: { default: null } },
  isolating: true,
};
const cellAttrs = (el: HTMLElement) => ({
  colspan: count(attr(el, 'colspan'), 100) ?? 1,
  rowspan: count(attr(el, 'rowspan'), 100) ?? 1,
});
const cellDom = (tag: string) => (node: Node): DOMOutputSpec => {
  const { colspan, rowspan } = node.attrs;
  return [tag, { colspan: colspan === 1 ? null : colspan, rowspan: rowspan === 1 ? null : rowspan }, 0];
};
const { table, table_row } = tableNodes({ tableGroup: 'block', cellContent: 'flow+', cellAttributes: {} });

const nodes: Record<string, NodeSpec> = {
  doc: { content: 'block+' },
  paragraph: { content: 'inline*', group: 'block flow', parseDOM: [{ tag: 'p' }], toDOM: () => ['p', 0] },
  heading: {
    attrs: { level: { default: 2 } },
    content: 'inline*',
    group: 'block flow',
    defining: true,
    parseDOM: [
      { tag: 'h1', attrs: { level: 2 } },
      ...[2, 3, 4, 5, 6].map((level) => ({ tag: `h${level}`, attrs: { level } })),
    ],
    toDOM: (node) => [`h${node.attrs.level}`, 0],
  },
  blockquote: {
    content: 'block+',
    group: 'block flow',
    defining: true,
    parseDOM: [{ tag: 'blockquote' }],
    toDOM: () => ['blockquote', 0],
  },
  callout: {
    attrs: { tone: { default: 'note' } },
    content: 'block+',
    group: 'block flow',
    defining: true,
    parseDOM: [
      {
        tag: 'aside[data-tone]',
        getAttrs: (el) => {
          const tone = attr(el, 'data-tone')?.trim() ?? '';
          return TONES.includes(tone) ? { tone } : false;
        },
      },
    ],
    toDOM: ({ attrs }) => ['aside', { 'data-tone': attrs.tone, role: 'note' }, 0],
  },
  // Text that folds out: the line that is always there, and what it opens. `html.ts` sees to it
  // that there is one such line and that it comes first.
  details: {
    content: 'summary block+',
    group: 'block flow',
    defining: true,
    parseDOM: [{ tag: 'details' }],
    toDOM: () => ['details', 0],
  },
  summary: {
    content: 'inline*',
    isolating: true,
    defining: true,
    parseDOM: [{ tag: 'summary' }],
    toDOM: () => ['summary', 0],
  },
  // A line with one link. Its words are the content, and say the same everywhere: no marks.
  button: {
    attrs: { href: {}, rel: { default: null }, target: { default: null }, look: { default: 'filled' } },
    content: 'text*',
    marks: '',
    group: 'block flow',
    isolating: true,
    parseDOM: [
      {
        tag: 'p[data-button]',
        priority: 60,
        contentElement: (el) => (el as Element).querySelector('a')!,
        getAttrs: (el) => {
          const look = attr(el, 'data-button')?.trim() ?? '';
          const link = el.querySelector('a');
          const to = linkAttrs(link);
          const words = (of: Element | null) => of?.textContent?.trim();
          return LOOKS.includes(look) && to.href && words(link) && words(link) === words(el) && !el.querySelector('img') ? { ...to, look } : false;
        },
      },
    ],
    toDOM: ({ attrs }) => ['p', { 'data-button': attrs.look }, ['a', linkDom(attrs), 0]],
  },
  code_block: {
    attrs: { language: { default: '' } },
    content: 'text*',
    marks: '',
    group: 'block flow',
    code: true,
    defining: true,
    parseDOM: [
      {
        tag: 'pre',
        preserveWhitespace: 'full',
        getAttrs: (el) => ({ language: languageOf(el.querySelector('code')?.className) || languageOf(el.className) }),
      },
    ],
    toDOM: ({ attrs }) => ['pre', ['code', { class: attrs.language ? `language-${attrs.language}` : null }, 0]],
  },
  bullet_list: {
    content: 'list_item+',
    group: 'block flow',
    parseDOM: [{ tag: 'ul' }],
    toDOM: () => ['ul', 0],
  },
  ordered_list: {
    attrs: { start: { default: 1 } },
    content: 'list_item+',
    group: 'block flow',
    parseDOM: [{ tag: 'ol', getAttrs: (el) => ({ start: count(attr(el, 'start'), 99_999) ?? 1 }) }],
    toDOM: ({ attrs }) => ['ol', { start: attrs.start === 1 ? null : attrs.start }, 0],
  },
  list_item: {
    // True or false for a task, null for any other item.
    attrs: { checked: { default: null } },
    content: 'block+',
    defining: true,
    parseDOM: [
      {
        tag: 'li',
        getAttrs: (el) => ({ checked: { true: true, false: false }[attr(el, 'data-checked') ?? ''] ?? null }),
      },
    ],
    toDOM: ({ attrs }) => ['li', { 'data-checked': attrs.checked === null ? null : String(attrs.checked) }, 0],
  },
  // `upload` names a picture on its way to the library. Until it is there, and
  // for a picture on another site, the figure holds the place and is not saved.
  figure: {
    attrs: {
      ...imageSpec,
      src: { default: '' },
      size: { default: null },
      href: { default: null },
      rel: { default: null },
      target: { default: null },
      upload: { default: null },
    },
    content: 'inline*',
    group: 'block flow',
    isolating: true,
    draggable: true,
    parseDOM: [
      { tag: 'figure', contentElement: caption, getAttrs: (el) => figureAttrs(el, el.querySelector('img')) },
      // A picture that cannot be shown as it is, wherever it stands.
      { tag: 'img', priority: 40, contentElement: caption, getAttrs: (el) => figureAttrs(null, el) },
    ],
    toDOM: ({ attrs }) => {
      const { upload, src, alt } = attrs;
      const img: DOMOutputSpec = mediaId(src) ? imageDom(attrs) : ['img', { 'data-upload': upload, src: src || null, alt }];
      return ['figure', { 'data-size': attrs.size }, attrs.href ? ['a', linkDom(attrs), img] : img, ['figcaption', 0]];
    },
  },
  // Pictures beside each other, each with a caption and a link of its own.
  gallery: {
    attrs: { columns: { default: 3 } },
    content: 'figure+',
    group: 'block flow',
    isolating: true,
    parseDOM: [
      {
        tag: 'ul[data-gallery]',
        priority: 60,
        contentElement: (el) => pictures(el as HTMLElement) as HTMLElement,
        getAttrs: (el) => pictures(el) && { columns: Math.min(5, Math.max(2, count(attr(el, 'data-gallery'), 99) ?? 3)) },
      },
    ],
    // Its pictures stand in it without a line of a list each, which only the published page has.
    toDOM: ({ attrs }) => ['ul', { 'data-gallery': attrs.columns, role: 'group' }, 0],
  },
  // A film or a recording, which plays where it stands, or a file to open. `name` is what
  // a player is called, and what is written on the link to a file.
  file: {
    attrs: {
      kind: { default: 'file' },
      src: { default: '' },
      name: { default: '' },
      width: { default: null },
      height: { default: null },
      size: { default: null },
      upload: { default: null },
    },
    content: 'inline*',
    group: 'block flow',
    isolating: true,
    draggable: true,
    parseDOM: [
      { tag: 'figure', priority: 55, contentElement: caption, getAttrs: (el) => fileAttrs(el, el.querySelector('video,audio') ?? onlyLink(el)) },
      { tag: 'video', contentElement: caption, getAttrs: (el) => fileAttrs(null, el) },
      { tag: 'audio', contentElement: caption, getAttrs: (el) => fileAttrs(null, el) },
    ],
    toDOM: ({ attrs }) => {
      const { kind, src, name, width, height, size, upload } = attrs;
      const shown: DOMOutputSpec = kind === 'file'
        ? ['a', { href: src || null, 'data-upload': upload }, name || t('richtext.schema.file')]
        : [kind, { src: src || null, 'data-upload': upload, 'aria-label': name || null, width, height }];
      return ['figure', { 'data-size': size }, shown, ['figcaption', 0]];
    },
  },
  embed: {
    attrs: { url: {}, size: { default: null } },
    content: 'inline*',
    group: 'block flow',
    isolating: true,
    draggable: true,
    parseDOM: [
      {
        tag: 'figure[data-embed]',
        priority: 60,
        contentElement: caption,
        getAttrs: (el) => {
          const url = embedUrl(attr(el, 'data-embed'));
          return url ? { url, size: sizeOf(el) } : false;
        },
      },
    ],
    toDOM: ({ attrs }) => ['figure', { 'data-embed': attrs.url, 'data-size': attrs.size }, ['figcaption', 0]],
  },
  horizontal_rule: { group: 'block flow', parseDOM: [{ tag: 'hr' }], toDOM: () => ['hr'] },
  table,
  table_row,
  table_cell: { ...cell, tableRole: 'cell', parseDOM: [{ tag: 'td', getAttrs: cellAttrs }], toDOM: cellDom('td') },
  table_header: { ...cell, tableRole: 'header_cell', parseDOM: [{ tag: 'th', getAttrs: cellAttrs }], toDOM: cellDom('th') },
  text: { group: 'inline' },
  image: {
    attrs: imageSpec,
    inline: true,
    group: 'inline',
    draggable: true,
    parseDOM: [{ tag: 'img[src]', getAttrs: (el) => imageAttrs(el) ?? false }],
    toDOM: ({ attrs }) => imageDom(attrs),
  },
  hard_break: {
    inline: true,
    group: 'inline',
    selectable: false,
    linebreakReplacement: true,
    parseDOM: [{ tag: 'br' }],
    toDOM: () => ['br'],
  },
};

function figureAttrs(figure: HTMLElement | null, img: HTMLElement | null) {
  if (!img) return false;
  const upload = attr(img, 'data-upload');
  const src = attr(img, 'src') ?? '';
  const image = imageAttrs(img) ?? { src: /^https?:/i.test(src) ? src : '', alt: attr(img, 'alt') ?? '', upload };
  if (!image.src && !upload) return false;
  return { ...image, size: figure && sizeOf(figure), ...linkAttrs(img.closest('a')) };
}

/** The figures of a gallery in a box of their own, or false when the list holds anything else. */
function pictures(list: HTMLElement): HTMLElement | false {
  const rest = list.cloneNode(true) as HTMLElement;
  const box = list.ownerDocument.createElement('div');
  for (const el of rest.querySelectorAll<HTMLElement>('figure,img')) {
    if (!rest.contains(el)) continue;
    const img = el.localName === 'img' ? el : el.querySelector('img');
    const top = el.localName === 'img' ? el.closest('a') ?? el : el;
    if (!figureAttrs(null, img) || el.hasAttribute('data-embed') || el.querySelector('video,audio') || top.localName === 'a' && top.textContent!.trim()) return false;
    box.append(top);
  }
  return !!box.firstChild && !rest.textContent!.trim() && !rest.querySelector('video,audio,hr') && box;
}

/** The link to a file that a figure is about, when nothing else is in it. */
function onlyLink(figure: HTMLElement): HTMLElement | null {
  const link = figure.querySelector<HTMLElement>('a');
  const rest = figure.cloneNode(true) as HTMLElement;
  rest.querySelector('figcaption')?.remove();
  const words = (el: Element | null) => el?.textContent?.trim();
  return link && !rest.querySelector('img') && words(rest) && words(rest) === words(rest.querySelector('a')) ? link : null;
}

function fileAttrs(figure: HTMLElement | null, el: HTMLElement | null) {
  if (!el) return false;
  const upload = attr(el, 'data-upload');
  const size = figure && sizeOf(figure);
  if (el.localName === 'a') {
    const src = attr(el, 'href')?.trim() ?? '';
    if (!upload && !fileKind(src.split(/[?#]/)[0])) return false;
    return { kind: 'file', src, name: el.textContent?.replace(/\s+/g, ' ').trim(), size, upload };
  }
  const kind = el.localName;
  const all = [el, ...el.querySelectorAll('source')].map((s) => s.getAttribute('src')?.trim() ?? '');
  // On another site it cannot play here, but whoever pasted it hears why.
  const src = all.find((s) => fileKind(s) === kind) ?? all.find((s) => /^https?:/i.test(s)) ?? '';
  if (!src && !upload) return false;
  const side = (name: string) => (kind === 'video' ? count(attr(el, name), 20_000) : null);
  return { kind, src, name: attr(el, 'aria-label') ?? '', width: side('width'), height: side('height'), size, upload };
}

/** Where a figure keeps its caption. Without one there is nothing to read. */
function caption(el: globalThis.Node): HTMLElement {
  return (el as Element).querySelector<HTMLElement>('figcaption') ?? (el.ownerDocument ?? document).createElement('figcaption');
}

const simple = (tag: string, ...others: string[]): MarkSpec => ({
  parseDOM: [tag, ...others].map((t) => ({ tag: t })),
  toDOM: () => [tag, 0],
});

// The first mark is the outermost element.
const marks: Record<string, MarkSpec> = {
  link: {
    attrs: { href: {}, rel: { default: null }, target: { default: null } },
    inclusive: false,
    parseDOM: [
      {
        tag: 'a[href]',
        getAttrs: (el) => {
          const link = linkAttrs(el);
          return link.href ? link : false;
        },
      },
    ],
    toDOM: ({ attrs }) => ['a', linkDom(attrs), 0],
  },
  strong: simple('strong', 'b'),
  em: simple('em', 'i'),
  underline: simple('u', 'ins'),
  strike: simple('s', 'del', 'strike'),
  highlight: simple('mark'),
  sub: { ...simple('sub'), excludes: 'sub sup' },
  sup: { ...simple('sup'), excludes: 'sub sup' },
  code: { ...simple('code'), code: true },
};

export const schema = new Schema({ nodes, marks });
