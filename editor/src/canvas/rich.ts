import { audio, button, drop, elements, rel, rename, sizes, tone, video } from '../../../crates/gesso-render/src/richtext.json';
import type { embedOf } from './embed';
import type { publishedUrl } from './url';

/** What rich text may hold, from the list publishing uses. */
export const RULES = {
  elements: elements as Record<string, string[][] | undefined>,
  rename: rename as Record<string, string | undefined>,
  drop,
  sizes,
  rel,
  video,
  audio,
  tone,
  button,
};

const INLINE = /^(a|b|br|code|em|i|mark|s|strong|sub|sup|u)$/;
const names = [...Object.keys(elements).map((n) => [n, n]), ...Object.entries(rename)];

/**
 * Finds a block or picture in rich text. Such text gets the look of `richtext.css`, and is
 * edited in the writing editor: in place on the canvas it would lose what it is made of.
 */
export const BLOCKS = new RegExp(`<(${names.flatMap(([n, to]) => (INLINE.test(to) ? [] : n)).join('|')})(?![a-z0-9])`, 'i');

export interface RichKit {
  rules: typeof RULES;
  blocks: RegExp;
  publishedUrl: typeof publishedUrl;
  embedOf: typeof embedOf;
}

/**
 * Rich text as nodes, with only the elements and attributes that publish. With `frame`, in the
 * form gesso-render publishes it (`Publisher` in richtext.rs); `frame` draws an embed.
 * Self-contained: injected into the canvas document via Function.prototype.toString.
 */
export function richNodes(
  html: string,
  { rules, blocks, publishedUrl, embedOf }: RichKit,
  frame?: (embed: { provider: string; title: string }) => Node,
): DocumentFragment {
  const { content } = Object.assign(document.createElement('template'), { innerHTML: html });
  const all = (selector: string) => [...content.querySelectorAll(selector)];
  const upTo = (max: number) => (v: string) => /^\d+$/.test(v) && +v > 0 && +v <= max && v;
  const plays = (kind: 'video' | 'audio') => (v: string) => /^\/media\/[0-9a-f]{64}\.\w+$/.test(v) && rules[kind].includes(v.slice(72)) && v;
  const checks: Record<string, (v: string) => string | false | null | undefined> = {
    audio: plays('audio'),
    video: plays('video'),
    blank: (v) => /^_blank$/i.test(v) && '_blank',
    bool: (v) => /^(true|false)$/.test(v) && v,
    embed: (v) => embedOf(v) && v,
    language: (v) => /(?:^|\s)(language-[a-z0-9+#._-]{1,32})(?=\s|$)/.exec(v)?.[1],
    link: (v) => publishedUrl(v),
    media: (v) => /^\/media\/[0-9a-f]{64}(-\d{1,5})?\.(jpg|png|webp|gif|svg)$/.test(v) && v,
    tone: (v) => rules.tone.includes(v) && v,
    button: (v) => rules.button.includes(v) && v,
    columns: (v) => `${Math.min(5, Math.max(2, +v || 3))}`,
    number: upTo(99999),
    pixels: upTo(20000),
    span: (v) => v !== '1' && upTo(100)(v),
    size: (v) => rules.sizes.includes(v) && v,
    rel: (v) => rules.rel.filter((r) => v.toLowerCase().split(/\s+/).includes(r)).join(' '),
  };

  for (const old of all('*')) {
    const name = rules.rename[old.localName] ?? old.localName;
    const allowed = rules.elements[name];
    if (rules.drop.includes(old.localName)) {
      old.remove();
      continue;
    }
    // An aside that is no callout goes like any other element that is not on the list.
    if (!allowed || name === 'aside' && !rules.tone.includes(old.getAttribute('data-tone')!)) {
      old.replaceWith(...old.childNodes);
      continue;
    }
    const node = document.createElement(name);
    for (const [key, rule] of allowed) {
      const raw = old.getAttribute(key);
      const kept = raw !== null && (rule === 'text' ? raw : checks[rule](raw.trim()));
      if (kept || kept === '' && rule === 'text') node.setAttribute(key, kept);
    }
    // The page a link opens in a new tab must not reach back to this one.
    const rel = node.getAttribute('rel');
    if (node.hasAttribute('target') && !rel?.includes('noopener')) node.setAttribute('rel', checks.rel(`${rel ?? ''} noopener`) as string);
    const player = name === 'video' || name === 'audio';
    if (player || name === 'img') {
      const src = player && [old, ...old.querySelectorAll('source')].map((el) => checks[name]((el.getAttribute('src') ?? '').trim())).find(Boolean);
      if (src) node.setAttribute('src', src);
      if (!node.hasAttribute('src')) {
        old.remove();
        continue;
      }
      if (!player && !node.hasAttribute('alt')) node.setAttribute('alt', '');
    }
    // What a player holds is for browsers that have none.
    if (!player) node.append(...old.childNodes);
    old.replaceWith(node);
  }
  if (!frame) return content;

  for (const table of all('table')) {
    const wrap = document.createElement('div');
    wrap.className = 'gesso-table';
    table.replaceWith(wrap);
    wrap.append(table);
  }
  for (const cell of all('th')) cell.setAttribute('scope', cell.closest('thead') ? 'col' : 'row');
  for (const item of all('li[data-checked]')) {
    // The first line of a task names its checkbox.
    const first = [...item.childNodes].find((n) => n.nodeType === 1 || n.textContent!.trim());
    const line = first?.nodeName === 'P' ? (first as Element) : item;
    const parts = [...line.childNodes];
    const end = parts.findIndex((n) => n.nodeName !== 'IMG' && blocks.test('<' + n.nodeName));
    const label = document.createElement('label');
    const box = document.createElement('input');
    box.setAttribute('type', 'checkbox');
    box.setAttribute('disabled', '');
    if (item.getAttribute('data-checked') === 'true') box.setAttribute('checked', '');
    label.append(box, ...(end < 0 ? parts : parts.slice(0, end)));
    line.prepend(label);
  }
  for (const callout of all('aside')) callout.setAttribute('role', 'note');
  for (const player of all('video,audio')) {
    player.setAttribute('preload', 'metadata');
    player.setAttribute('controls', '');
    if (player.localName === 'video') player.setAttribute('playsinline', '');
  }
  for (const link of all('figure>a')) {
    const name = link.textContent!.trim();
    const ext = /\.(\w+)([?#]|$)/.exec(link.getAttribute('href') ?? '')?.[1];
    if (link.childElementCount || !ext) continue;
    (link.parentNode as Element).className = 'gesso-file';
    if (ext !== 'pdf') link.setAttribute('download', name.toLowerCase().endsWith('.' + ext) ? name : `${name}.${ext}`);
    const [words, type] = ['span', 'small'].map((tag) => document.createElement(tag));
    words.append(...link.childNodes);
    type.append(ext.toUpperCase());
    link.append(words, ' ', type);
  }
  for (const figure of all('figure[data-embed]')) {
    const embed = embedOf(figure.getAttribute('data-embed'));
    figure.removeAttribute('data-embed');
    if (embed) figure.prepend(frame(embed));
  }
  return content;
}
