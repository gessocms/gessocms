import { blockOf, type Prop } from '../blocks/registry';
import type { Node } from './types';

export function isRecord(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

/** Same cap as `set_content` / `validateNode` so a loaded page cannot carry unbounded text. */
export const MAX_STRING_LEN = 32 * 1024;

/** With `code:` and an id: what an owner let in from another service. The server says where it may stand. */
const HREF = /^(https?:\/\/|mailto:|tel:|code:\w{26}$|\/(?![/\\])|#)/i;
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

type StyleCheck = (key: string, value: unknown) => boolean;

/**
 * Which styles there are, and what each takes, is a long list. It comes with patch.ts, before
 * anything can be edited or pasted. The page that opens first comes from the server, which has
 * that list too, and the canvas checks each style again before it draws it. So until then it is
 * enough that a value has nothing in it that could end the style or load something.
 */
let styleCheck: StyleCheck = (_, v) => typeof v === 'string' && !!v.trim() && v.length <= 256 && /^[\w#.,%+\-*/()!\s'"]+$/.test(v) && !/\/\*|(url|image|set|fade|src|expression|element|attr|paint)\s*\(/i.test(v);
export const checkStylesWith = (check: StyleCheck) => {
  styleCheck = check;
};

/** Same token rules as `cssOk`; any allowlisted property name is used as the key. */
export function isCssValue(v: unknown): v is string {
  return styleCheck('color', v);
}

function isLen(v: unknown): boolean {
  return typeof v === 'number' || isCssValue(v);
}

/** Same HTML fragment id rule as `looks_like_anchor` in gesso-core. */
function isAnchor(v: unknown): v is string {
  return typeof v === 'string' && /^[A-Za-z][A-Za-z0-9-]{0,63}$/.test(v);
}

/** The same rule as `is_own` in gesso-core's parts.rs. */
function isOwn(v: unknown): boolean {
  return (
    isRecord(v) &&
    Object.values(v).every(
      (own) =>
        isRecord(own) &&
        Object.entries(own).every(([key, value]) =>
          key === 'hidden' ? value === true : key === 'href' ? isHref(value) : key === 'src' ? isImgSrc(value) : (key === 'text' || key === 'alt') && typeof value === 'string',
        ),
    )
  );
}

const isStr = (v: unknown) => typeof v === 'string';
/** The rest are words. A look, an icon or a form is checked by the server, which knows what there is. */
const VALID: Partial<Record<Prop['type'], (v: unknown, prop: Prop) => boolean>> = {
  url: isHref,
  picture: isImgSrc,
  flag: (v) => typeof v === 'boolean',
  choice: (v, { options }) => !!options?.includes(v as string),
  number: (v, { min = 0, max = Infinity }) => typeof v === 'number' && v >= min && v <= max,
  level: (v) => typeof v === 'number' && v > 0 && v < 7,
  length: isLen,
  anchor: isAnchor,
  own: isOwn,
  variants: Array.isArray,
  shared: isRecord,
  fields: isRecord,
  options: isRecord,
};
/** What the page around a shared part has, and any block in one. The server checks what is in them. */
const VARIANTS = { variants: { type: 'variants' } } as const;
const SHARED = { shared: { type: 'shared' } } as const;
/** What any block may have, from shared-props.json in gesso-core. */
const ANY: Record<string, (v: unknown) => boolean> = { classes: isStr, local: isStr, called: isStr, where: isRecord };

function styleOk(v: unknown): boolean {
  if (v === undefined) return true;
  if (!isRecord(v)) return false;
  return Object.entries(v).every(([k, x]) => styleCheck(k, x));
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

export function hasValidProps(v: unknown): v is Node {
  if (!isRecord(v) || typeof v.kind !== 'string' || !isRecord(v.props) || !styleOk(v.style)) return false;
  const block = blockOf(v.kind);
  if (!block && v.kind !== 'page') return false;
  const known: Record<string, Prop> = block ? { ...block.props, ...SHARED } : VARIANTS;
  const { props } = v;
  return (
    Object.keys(props).every((key) => Object.hasOwn(known, key) || (Object.hasOwn(ANY, key) && ANY[key](props[key]))) &&
    Object.entries(known).every(([key, prop]) => (props[key] === undefined ? !prop.required : (VALID[prop.type] ?? isStr)(props[key], prop)))
  );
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
