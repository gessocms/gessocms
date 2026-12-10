import type { Node } from './types';

export function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

const PROP_KEYS = new Map<unknown, readonly string[]>([
  ['page', []],
  ['section', ['padding']],
  ['container', ['padding', 'gap']],
  ['heading', ['text', 'level']],
  ['text', ['text']],
  ['image', ['src', 'alt']],
  ['button', ['label', 'href']],
  ['link', ['href', 'text']],
  ['collection-list', []],
]);

const HREF = /^(https?:\/\/|mailto:|tel:|\/(?![/\\])|#)/i;
const DATA_IMG = /^data:image\/(?:png|jpe?g|gif|webp);base64,[a-z0-9+/]+=*$/i;

function isHref(v: unknown): v is string {
  return typeof v === 'string' && HREF.test(v);
}

function isImgSrc(v: unknown): v is string {
  return typeof v === 'string' && (HREF.test(v) || DATA_IMG.test(v));
}

function isOptNum(v: unknown): boolean {
  return v === undefined || typeof v === 'number';
}

function isOptStr(v: unknown): boolean {
  return v === undefined || typeof v === 'string';
}

export function hasValidProps(v: unknown): v is Node {
  if (!isRecord(v)) return false;
  const props = v.props;
  const allowed = PROP_KEYS.get(v.kind);
  if (!isRecord(props) || !allowed || !Object.keys(props).every((k) => allowed.includes(k))) return false;
  switch (v.kind) {
    case 'page':
      return true;
    case 'section':
      return typeof props.padding === 'number';
    case 'container':
      return isOptNum(props.padding) && isOptNum(props.gap);
    case 'heading':
      return (
        typeof props.text === 'string' &&
        (props.level === 1 || props.level === 2 || props.level === 3 || props.level === 4 || props.level === 5 || props.level === 6)
      );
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
    Object.keys(v).every((k) => ['id', 'kind', 'props', 'children'].includes(k)) &&
    typeof v.id === 'string' &&
    Array.isArray(v.children) &&
    v.children.every(isNode) &&
    hasValidProps(v)
  );
}
