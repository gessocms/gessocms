/** What the blocks of a page need in dark mode besides the names of the theme, as `adapt` in crates/gesso-render/src/dark.rs. */
import type { LookStyle, Named } from '../look/names';
import { read, readable, toHex, type Rgb } from '../pages/themeColors';
import type { Node } from '../state/types';
import { mirrored } from './mirror';

type Style = Record<string, string>;
type Look = Pick<LookStyle, 'id' | 'style'>;
/** The colours and styles of a site, as `GET /sites/{id}/design` sends them. */
export type NightNames = { colors: Pick<Named, 'id' | 'css' | 'value' | 'dark' | 'changed'>[]; own: { colors?: { id: string; dark?: string }[] }; text: Look[]; buttons: Look[]; classes: Look[] };

const BEHIND = ['background', 'background-color', 'background-image'];
const NONE = /^(transparent|none|inherit|initial|unset|currentcolor)$/i;
const OF_THE_PAGE = ['--site-paper', '--site-surface', '--site-line'];

/** The accent and the text on it change together, so a button in them is the same as every other one of the site. */
const PAIR = /^var\(--site-(on-)?accent\)$/;
const isPair = (style: Style) => !!style['background-color'] && !!style.color && style['background-color'] !== style.color &&
  Object.entries(style).every(([key, css]) => !/(^|:)(color|background(-[a-z-]+)?)$/.test(key) || PAIR.test(css.trim()));

/** What a block wears and says itself. */
export function worn(node: Node, names: Pick<NightNames, 'text' | 'buttons' | 'classes'>): Style {
  const family = node.kind === 'button' ? names.buttons : names.text;
  const look = 'look' in node.props && node.props.look;
  const classes = ('classes' in node.props && node.props.classes ? node.props.classes : '').split(' ');
  const looks = [...family.filter(({ id }) => id === look), ...names.classes.filter(({ id }) => classes.includes(id))];
  return Object.assign({}, ...looks.map(({ style }) => style), node.style);
}

/** What the canvas draws besides the styles of the blocks: in dark mode, with `names`, and on a page that is read the other way. */
export function besides(roots: Node[], names?: NightNames, turned?: boolean): Record<string, Style> {
  return Object.assign({}, ...roots.map((root) => {
    const dark = names && night(root, names);
    return turned ? mirrored(root, dark) : dark;
  }));
}

/** Styles by the id of a block. Blocks that need none are left out. */
export function night(root: Node, names: NightNames): Record<string, Style> {
  const found: Record<string, Style> = {};
  const dark = (id: string) => read(names.colors.find((one) => one.id === id)?.dark ?? '') ?? [0, 0, 0];
  const ink = dark('ink');
  const on: Rgb[] = [dark('paper'), dark('surface')];
  const ownDark = (variable: string) => !!names.own.colors?.some((one) => one.dark !== undefined && names.colors.find(({ id }) => id === one.id)?.css === `var(${variable})`);
  /** Whether a background is one of the page in both modes, or none. */
  const follows = (css: string) => {
    const name = /--site-[\w-]+/.exec(css)?.[0];
    return name ? OF_THE_PAGE.includes(name) || ownDark(name) : NONE.test(css.trim());
  };
  /** Whether it is only shapes in the colours of the theme, with nothing to read in it. They all change together. */
  const isDrawn = (node: Node, style = worn(node, names)): boolean =>
    /^(section|container|columns|button-group|gallery|social-links|spacer)$/.test(node.kind) && !node.binding && !('text' in node.props && node.props.text) &&
    Object.entries(style).every(([key, css]) => !/(^|:)background(-color|-image)?$/.test(key) || follows(css) ||
      (/--site-/.test(css) && !/#|rgb|hsl|url\(/.test(css) && (css.match(/--site-[\w-]+/g) ?? []).every((name) => !name.startsWith('--site-c-') || ownDark(name)))) &&
    node.children.every((child) => isDrawn(child));
  const visit = (node: Node, inherited: string, light: boolean, drawn: boolean) => {
    const style = worn(node, names);
    const more: Style = {};
    const fixed = !BEHIND.some((p) => style['dark:' + p]) && !(node.kind === 'button' && isPair(style)) &&
      (BEHIND.some((p) => style[p] && !follows(style[p])) || node.children.some((child) => child.kind === 'image' && child.style?.position === 'absolute'));
    drawn ||= !light && fixed && isDrawn(node, style);
    if (!light && fixed && !drawn) {
      light = true;
      more['color-scheme'] = 'light';
      if (!style.color) more.color = inherited;
    }
    if (!light) {
      for (const [key, css] of Object.entries(style)) {
        const found = /^(tablet:|mobile:)?(dark:)?([a-z-]+:)?color$/.exec(key);
        const inDark = found && `${found[1] ?? ''}dark:${found[3] ?? ''}color`;
        if (!inDark || found[2] || style[inDark]) continue;
        const named = /^var\(--site-c-/.test(css) ? names.colors.find((one) => one.css === css && !ownDark(css.slice(4, -1)))?.value ?? '' : css;
        const color = read(named);
        const kept = color && readable(color, ink, on);
        if (kept && toHex(kept) !== toHex(color)) more[inDark] = toHex(kept);
      }
    }
    if (Object.keys(more).length) found[node.id] = more;
    for (const child of node.children) visit(child, style.color ?? inherited, light, drawn);
  };
  visit(root, 'var(--site-ink)', false, false);
  return found;
}
