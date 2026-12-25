import type { DeviceId } from '../../state/device';
import type { Node, StateName, StyleKey, StyleName } from '../../state';
import { SIDES, parseShorthand, readProp, readSides, sidesEqual, type Side } from './style';

/** Prefix of the style keys a device writes. Narrower screens inherit from wider ones. */
export type At = '' | 'tablet:' | 'mobile:';
export type Write = { prop: StyleKey; value: string };
type Box = 'padding' | 'margin';

const ORDER: readonly At[] = ['', 'tablet:', 'mobile:'];

export const atDevice = (device: DeviceId): At => (device === 'desktop' ? '' : `${device}:`);

/** What a later shorthand sets back, as in CSS. */
function resets(prop: string): RegExp | null {
  if (prop === 'padding' || prop === 'margin') return new RegExp(`^${prop}-`);
  if (prop === 'gap') return /^(row|column)-gap$/;
  if (prop === 'border') return /^border-(?!radius)/;
  if (prop === 'background') return /^background-/;
  if (prop === 'flex') return /^flex-(basis|grow|shrink)$/;
  return null;
}

/** The styles in force at a device, by bare name, in the order the published CSS applies them. */
export function styleAt(node: Pick<Node, 'style' | 'props'>, at: At): Record<string, string> {
  const own: Record<string, unknown> = { ...node.style };
  // Older pages keep these two as numbers beside the style.
  for (const key of ['padding', 'gap']) if (!(key in own) && key in node.props) own[key] = Reflect.get(node.props, key);
  const keys = Object.keys(own).sort();
  const out: Record<string, string> = {};
  for (const layer of ORDER.slice(0, ORDER.indexOf(at) + 1)) {
    for (const key of keys) {
      if (layer ? !key.startsWith(layer) : key.includes(':')) continue;
      const prop = key.slice(layer.length);
      const cleared = resets(prop);
      if (cleared) for (const k of Object.keys(out)) if (cleared.test(k)) delete out[k];
      out[prop] = readProp(own, key);
    }
  }
  return out;
}

/** When a style applies besides the width: in dark mode, in a state, or both. */
export type State = `${'' | 'dark:'}${'' | `${StateName}:`}`;

/** What a block changes then, in force at a device, by bare name. */
export function stateAt(style: object = {}, at: At, state: State): Record<string, string> {
  const out: Record<string, string> = {};
  for (const layer of ORDER.slice(0, ORDER.indexOf(at) + 1)) {
    for (const key of Object.keys(style)) if (key.startsWith(layer + state)) out[key.slice(layer.length + state.length)] = readProp(style, key);
  }
  return out;
}

/** Keys the device sets itself, rather than taking from a wider screen. */
export function overrides(node: Node, at: At | `${At}${State}`): StyleKey[] {
  return at ? (Object.keys(node.style ?? {}) as StyleKey[]).filter((key) => key.startsWith(at)) : [];
}

/** Narrower devices that set one of `props` themselves, so an edit here does not reach them. */
export function narrower(node: Node, at: At, props: readonly StyleName[], state: State = ''): string[] {
  return ORDER.slice(ORDER.indexOf(at) + 1)
    .filter((layer) => props.some((p) => Object.hasOwn(node.style ?? {}, layer + state + p)))
    .map((layer) => layer.slice(0, -1));
}

export const sideNames = (box: Box): StyleName[] => SIDES.map((side): StyleName => `${box}-${side}`);

/** One value for all four sides. */
export function allSides(at: At, box: Box, value: string): Write[] {
  return [{ prop: `${at}${box}`, value }, ...sideNames(box).map((p): Write => ({ prop: `${at}${p}`, value: '' }))];
}

/** One side. A shorthand set at this device is split first, so the other three keep their value. */
export function oneSide(node: Node, at: At, box: Box, side: Side, value: string): Write[] {
  const short = readProp(node.style ?? {}, at + box) || (at ? '' : (styleAt(node, '')[box] ?? ''));
  const edit: Write = { prop: `${at}${box}-${side}`, value };
  if (!short) return [edit];
  const sides = { ...parseShorthand(short), ...own(node, at, box), [side]: value };
  return [{ prop: `${at}${box}`, value: '' }, ...SIDES.map((s): Write => ({ prop: `${at}${box}-${s}`, value: sides[s] }))];
}

function own(node: Node, at: At, box: Box): Partial<Record<Side, string>> {
  const out: Partial<Record<Side, string>> = {};
  for (const side of SIDES) {
    const v = readProp(node.style ?? {}, `${at}${box}-${side}`);
    if (v) out[side] = v;
  }
  return out;
}

export function isLinked(node: Node, at: At, box: Box): boolean {
  return sidesEqual(readSides(styleAt(node, at), box));
}
