import { cssOk } from '../canvas/css';
import type { Node } from './types';

export function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

/** Same cap as `set_content` / `validateNode` so a loaded page cannot carry unbounded text. */
export const MAX_STRING_LEN = 32 * 1024;

const PROP_KEYS = {
  page: [],
  section: ['padding', 'anchor'],
  container: ['padding', 'gap', 'anchor'],
  heading: ['text', 'level', 'rich'],
  text: ['text', 'rich'],
  image: ['src', 'alt'],
  button: ['label', 'href'],
  link: ['href', 'text'],
  embed: ['href', 'text'],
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

function isOptBool(v: unknown): boolean {
  return v === undefined || v === true || v === false;
}

/** Same token rules as `cssOk`; any allowlisted property name is used as the key. */
export function isCssValue(v: unknown): v is string {
  return cssOk('color', v);
}

function isLen(v: unknown): boolean {
  return typeof v === 'number' || isCssValue(v);
}

function isOptLen(v: unknown): boolean {
  return v === undefined || isLen(v);
}

/** Same HTML fragment id rule as `looks_like_anchor` in gesso-core. */
function isAnchor(v: unknown): v is string {
  return typeof v === 'string' && /^[A-Za-z][A-Za-z0-9-]{0,63}$/.test(v);
}

function isOptAnchor(v: unknown): boolean {
  return v === undefined || isAnchor(v);
}

function extraOk(allowed: readonly string[], props: Record<string, unknown>): boolean {
  return Object.keys(props).every((k) => allowed.includes(k) || (k === 'format' && typeof props.format === 'string'));
}

function styleOk(v: unknown): boolean {
  if (v === undefined) return true;
  if (!isRecord(v)) return false;
  return Object.entries(v).every(([k, x]) => cssOk(k, x));
}

/** Shape only. The server checks names, and which settings exist. */
export function isBinding(v: unknown): boolean {
  return (
    isRecord(v) &&
    typeof v.collection === 'string' &&
    isOptStr(v.field) &&
    isOptStr(v.href) &&
    (v.props === undefined || (isRecord(v.props) && Object.values(v.props).every(isOptStr))) &&
    (v.list === undefined || isRecord(v.list))
  );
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
    case 'embed':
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
  if (!extraOk(PROP_KEYS[kind], props) || !styleOk(v.style)) return false;
  switch (kind) {
    case 'page':
      return true;
    case 'section':
      return isOptLen(props.padding) && isOptAnchor(props.anchor);
    case 'container':
      return isOptLen(props.padding) && isOptLen(props.gap) && isOptAnchor(props.anchor);
    case 'heading':
      return (
        typeof props.text === 'string' &&
        typeof props.level === 'number' &&
        props.level > 0 &&
        props.level < 7 &&
        isOptBool(props.rich)
      );
    case 'text':
      return typeof props.text === 'string' && isOptBool(props.rich);
    case 'image':
      return (props.src === undefined || isImgSrc(props.src)) && isOptStr(props.alt);
    case 'button':
      return typeof props.label === 'string' && (props.href === undefined || isHref(props.href));
    case 'link':
      return (props.href === undefined || isHref(props.href)) && isOptStr(props.text);
    case 'embed':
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
    Object.keys(v).every((k) => ['id', 'kind', 'props', 'style', 'content', 'binding', 'children'].includes(k)) &&
    typeof v.id === 'string' &&
    (v.content === undefined ||
      (typeof v.content === 'string' && v.content.length <= MAX_STRING_LEN)) &&
    (v.binding === undefined || isBinding(v.binding)) &&
    Array.isArray(v.children) &&
    v.children.every(isNode) &&
    hasValidProps(v)
  );
}
