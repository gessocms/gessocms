import type { Node } from './types';

/** Same cap as `set_content` / `validateNode` so a loaded page cannot carry unbounded text. */
export const MAX_STRING_LEN = 32 * 1024;

export function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

const PROP_KEYS = {
  page: [],
  section: ['padding'],
  container: ['padding', 'gap'],
  heading: ['text', 'level'],
  text: ['text'],
  image: ['src', 'alt'],
  button: ['label', 'href'],
  link: ['href', 'text'],
  'collection-list': [],
} satisfies Record<Node['kind'], readonly string[]>;

const HREF = /^(https?:\/\/|mailto:|tel:|\/(?![/\\])|#)/i;
const DATA_IMG = /^data:image\/(?:png|jpe?g|gif|webp);base64,[a-z0-9+/]+=*$/i;

function isHref(v: unknown): v is string {
  return typeof v === 'string' && HREF.test(v);
}

function isImgSrc(v: unknown): v is string {
  return typeof v === 'string' && (HREF.test(v) || DATA_IMG.test(v));
}

function isOptStr(v: unknown): boolean {
  return v === undefined || typeof v === 'string';
}

/** Safe CSS value: no url(), expression, breakout, or oversized payload. */
export function isCssValue(v: unknown): v is string {
  return (
    typeof v === 'string' &&
    v.length > 0 &&
    v.length <= 256 &&
    !/url\s*\(|expression\s*\(|javascript:|;|<\/|\/\*/i.test(v) &&
    /^[a-zA-Z0-9#.,%+\-*/()!\s'"_]+$/.test(v)
  );
}

function isCssName(k: string): boolean {
  return /^[a-z]+(?:-[a-z]+)*$/.test(k);
}

function isLen(v: unknown): boolean {
  return typeof v === 'number' || isCssValue(v);
}

function isOptLen(v: unknown): boolean {
  return v === undefined || isLen(v);
}

function extraOk(allowed: readonly string[], props: Record<string, unknown>): boolean {
  return Object.keys(props).every((k) => allowed.includes(k) || (isCssName(k) && isCssValue(props[k])));
}

function isNodeKind(k: string): k is Node['kind'] {
  switch (k) {
    case 'page':
    case 'section':
    case 'container':
    case 'heading':
    case 'text':
    case 'image':
    case 'button':
    case 'link':
    case 'collection-list':
      return true;
    default:
      return false;
  }
}

export function hasValidProps(v: unknown): v is Node {
  if (!isRecord(v)) return false;
  const props = v.props;
  const kind = v.kind;
  if (typeof kind !== 'string' || !isNodeKind(kind) || !isRecord(props)) return false;
  if (!extraOk(PROP_KEYS[kind], props)) return false;
  switch (kind) {
    case 'page':
      return true;
    case 'section':
      return isOptLen(props.padding);
    case 'container':
      return isOptLen(props.padding) && isOptLen(props.gap);
    case 'heading':
      return typeof props.text === 'string' && (props.level === 1 || props.level === 2 || props.level === 3);
    case 'text':
      return typeof props.text === 'string';
    case 'image':
      return (props.src === undefined || isImgSrc(props.src)) && isOptStr(props.alt);
    case 'button':
      return typeof props.label === 'string' && isHref(props.href);
    case 'link':
      return (props.href === undefined || isHref(props.href)) && isOptStr(props.text);
    case 'collection-list':
      return true;
    default:
      return false;
  }
}

export function isNode(v: unknown): v is Node {
  return (
    isRecord(v) &&
    Object.keys(v).every((k) => ['id', 'kind', 'props', 'content', 'children'].includes(k)) &&
    typeof v.id === 'string' &&
    (v.content === undefined ||
      (typeof v.content === 'string' && v.content.length <= MAX_STRING_LEN)) &&
    Array.isArray(v.children) &&
    v.children.every(isNode) &&
    hasValidProps(v)
  );
}
