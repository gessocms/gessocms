/**
 * A number or an address that people read, and the one its link leads to, are the same thing to whoever
 * changes it. So the link follows as long as both said the same.
 */
import type { Node, Patch } from '../state/types';
import { callUrl, mailUrl } from './dial';

const only = (text: string, what: RegExp): string => {
  const all = text.match(what);
  return all?.length === 1 ? all[0] : '';
};
const numberIn = (text: string) => only(text, /\+?\(?\d[\d()./\s-]{3,}\d/g);
const mailIn = (text: string) => only(text, /[^\s<>"(),;:]+@[^\s<>"(),;:@]+\.[a-z]{2,}/gi);
const digits = (text: string) => text.replace(/\D/g, '');

/** Where a link leads once its text says `now`. Nothing when it never said where it leads. */
export function targetOf(href: string, was: string, now: string): string | undefined {
  if (/^mailto:/i.test(href)) {
    const [address, more] = href.slice(7).split('?');
    const mail = mailIn(was);
    if (!mail || mailUrl(mail).slice(7).toLowerCase() !== mailUrl(decode(address)).slice(7).toLowerCase()) return;
    return mailIn(now) ? mailUrl(mailIn(now)) + (more ? '?' + more : '') : href;
  }
  if (!/^tel:/i.test(href)) return;
  const [old, next] = [numberIn(was), numberIn(now)];
  const dialled = digits(href);
  // Written as at home, dialled with the country in front.
  const home = digits(old).replace(/^0/, '');
  const same = !!old && digits(callUrl(old)) === dialled;
  if (!same && (old.startsWith('+') || home.length < 5 || !dialled.endsWith(home))) return;
  if (!next) return href;
  if (same || next.startsWith('+')) return callUrl(next);
  return `tel:${href[4] === '+' ? '+' : ''}${dialled.slice(0, -home.length)}${digits(next).replace(/^0/, '')}`;
}

function decode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

const LINK = /(<a\b[^>]*?\shref=")((?:tel|mailto):[^"]*)("[^>]*>)(.*?)(?=<\/a>)/gis;
const words = (html: string) => html.replace(/<[^>]*>/g, '').replace(/&nbsp;/g, ' ').replace(/&amp;/g, '&');

/**
 * A rich text with what its links for calls and mail lead to, now that it reads `next`. `said` keeps what they
 * said while they were right, as the editor goes on sending the old ones.
 */
export function followLinks(said: Map<string, string>, now: string, next: string): string {
  if (!/href="(tel|mailto):/i.test(next)) return next;
  for (const [, , href, , text] of now.matchAll(LINK)) if (targetOf(href, words(text), '')) said.set(href, words(text));
  return next.replace(LINK, (all, before: string, href: string, after: string, text: string) => {
    const to = said.has(href) && targetOf(href, said.get(href)!, words(text));
    return to ? before + to + after + text : all;
  });
}

/** The text as it was when somebody began to write in this block. */
let start: { id: string; said: string; href: string; wrote: string } | undefined;
/** What the links in this text said. */
let links: { id: string; said: Map<string, string> } | undefined;
const settled = () => void (start = undefined);
globalThis.addEventListener?.('gesso:writing', settled);
globalThis.addEventListener?.('focusin', settled);

/** The same patch, with what the links of the block lead to. */
export function withTarget(node: Node, patch: Patch): Patch {
  const op = patch.find((op) => op.op === 'set' && op.id === node.id && (op.prop === 'text' || op.prop === 'label'));
  if (op?.op !== 'set' || typeof op.value !== 'string') return patch;
  const props = node.props as Record<string, unknown>;
  const now = String(props[op.prop] ?? '');
  if (typeof props.href === 'string') {
    if (start?.id !== node.id || start.wrote !== now) start = { id: node.id, said: now, href: props.href, wrote: now };
    start.wrote = op.value;
    const value = targetOf(start.href, start.said, op.value);
    return value === undefined ? patch : [...patch, { op: 'set', id: node.id, prop: 'href', value }];
  }
  if (!/href="(tel|mailto):/i.test(op.value)) return patch;
  if (links?.id !== node.id) links = { id: node.id, said: new Map() };
  const value = followLinks(links.said, now, op.value);
  return patch.flatMap((other) => (other !== op ? [other] : value === now ? [] : [{ op: 'set' as const, id: op.id, prop: 'text' as const, value }]));
}
