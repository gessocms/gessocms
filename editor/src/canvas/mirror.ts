/**
 * Styles for a page that is read in the other direction than its design was made for, as
 * gesso-core/src/mirror.rs turns them for visitors. Both are held to mirror.cases.json.
 */
import type { Node } from '../state/types';

type Style = Record<string, string>;

const TURNED: Record<string, string> = { left: 'right', right: 'left' };
const SIDES = /^(margin|padding|inset|scroll-margin|scroll-padding|border-width|border-style|border-color)$/;

/** The parts of a value, without cutting inside of brackets. */
const tokens = (value: string) => value.match(/(?:[^\s()]|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))+/g) ?? [];

export function mirror(prop: string, value: string): [string, string] {
  const name = prop.split('-').map((part) => TURNED[part] ?? part).join('-');
  if (/^(text-align|float|clear|justify-(content|self|items))$/.test(prop)) return [name, TURNED[value.trim()] ?? value];
  const [a, b, c, d, more] = tokens(value);
  if (SIDES.test(prop) && d && !more) return [name, `${a} ${d} ${c} ${b}`];
  // From the top left corner on, clockwise.
  if (prop === 'border-radius' && b && !more && !value.includes('/')) return [name, d ? `${b} ${a} ${d} ${c}` : c ? `${b} ${a} ${b} ${c}` : `${b} ${a}`];
  return [name, value];
}

/** What to draw instead of the styles that a block has, by its id. `more` is what it gets in dark mode. An empty one is left out. */
export function mirrored(root: Node, more: Record<string, Style> = {}): Record<string, Style> {
  const found: Record<string, Style> = {};
  const visit = (node: Node) => {
    const own = (node.style ?? {}) as Style;
    const next: Style = {};
    for (const [key, value] of Object.entries({ ...own, ...more[node.id] })) {
      const at = key.lastIndexOf(':') + 1;
      const [name, turned] = mirror(key.slice(at), value);
      next[key.slice(0, at) + name] = turned;
    }
    const changed = Object.entries(next).filter(([key, value]) => own[key] !== value);
    const gone = Object.keys(own).filter((key) => !(key in next)).map((key) => [key, '']);
    if (changed.length || gone.length) found[node.id] = Object.fromEntries([...changed, ...gone]);
    node.children.forEach(visit);
  };
  visit(root);
  return found;
}
