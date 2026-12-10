import type { Node } from './types';

export function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

const PROP_KEYS = new Map<unknown, readonly string[]>([
  ['page', []],
  ['section', ['padding']],
  ['heading', ['text', 'level']],
  ['text', ['text']],
  ['button', ['label', 'href']],
]);

const HREF = /^(https?:\/\/|mailto:|tel:|\/(?![/\\])|#)/i;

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
    case 'heading':
      return typeof props.text === 'string' && (props.level === 1 || props.level === 2 || props.level === 3);
    case 'text':
      return typeof props.text === 'string';
    case 'button':
      return typeof props.label === 'string' && typeof props.href === 'string' && HREF.test(props.href);
    default:
      return false;
  }
}

export function isNode(v: unknown): v is Node {
  return (
    isRecord(v) &&
    Object.keys(v).every((k) => ['id', 'kind', 'props', 'content', 'children'].includes(k)) &&
    typeof v.id === 'string' &&
    (v.content === undefined || typeof v.content === 'string') &&
    Array.isArray(v.children) &&
    v.children.every(isNode) &&
    hasValidProps(v)
  );
}
