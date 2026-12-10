import type { Node } from './types';

export function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

const HREF = /^(https?:\/\/|mailto:|tel:|\/(?![/\\])|#)/i;

export function hasValidProps(v: unknown): v is Node {
  if (!isRecord(v)) return false;
  const props = v.props;
  if (!isRecord(props)) return false;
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
  return isRecord(v) && typeof v.id === 'string' && Array.isArray(v.children) && v.children.every(isNode) && hasValidProps(v);
}
