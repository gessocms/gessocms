import type { Plugin } from 'vite';
import grammar from '../../crates/gesso-core/src/grammar.json' with { type: 'json' };
import source from '../../crates/gesso-core/src/styles.json' with { type: 'json' };

type Prop = { states?: boolean; value?: string | string[]; theme?: string; px?: boolean };
type State = { id: string; before?: string; after?: string; on: string; only?: string[]; also?: string[] };

const styles = Object.entries(source as Record<string, Prop>);
const states = grammar.states as State[];

/** One expression for exactly these words. What several of them start with is written once. */
export function oneOf(words: string[]): string {
  const next = new Map<string, string[]>();
  for (const word of words) if (word) next.set(word[0], [...(next.get(word[0]) ?? []), word.slice(1)]);
  const parts = [...next].map(([letter, rest]) => letter + oneOf(rest));
  if (!parts.length) return '';
  const all = parts.length > 1 || words.includes('') ? `(?:${parts.join('|')})` : parts[0];
  return words.includes('') ? all + '?' : all;
}

const taking = (kind: string) => styles.flatMap(([name, { value }]) => (value === kind ? [name] : []));

/** `Key` of gesso-core: a width, dark mode, a state, a property. */
function key(): string {
  const plain = styles.flatMap(([name, prop]) => (prop.states ? [name] : []));
  const own = states.map(({ id, only, also = [] }) => ({ id, props: only ?? [...plain, ...also].sort() }));
  const enter = own.find(({ id }) => id === 'enter')!;
  const same: Record<string, string[]> = {};
  for (const one of own) if (one !== enter) (same[oneOf(one.props)] ??= []).push(one.id);
  const after = Object.entries(same).map(([props, all]) => `${oneOf(all)}:(?=${props}$)`);
  const widths = oneOf(Object.keys(grammar.widths).map((name) => name + ':'));
  return `^(?:enter:(?=${oneOf(enter.props)}$)|(?:${widths})?(?:dark:)?(?:${after.join('|')})?)(${oneOf(styles.map(([name]) => name))})$`;
}

/**
 * The check that every page needs, made from the two files that the server follows. It is written
 * out as one function without anything around it, because the canvas gets its source text.
 */
function check(): string {
  const { any, ...more } = grammar.functions;
  const own = Object.entries(more).map(([kind, names]) => `/^${oneOf(taking(kind))}$/.test(p)?/^${oneOf([...any, ...names])}$/i`);
  return (
    `export function cssOk(k,v){const p=typeof k==='string'&&/${key()}/.exec(k)?.[1];if(!p||typeof v!=='string'||!v.trim()||v.length>256)return false;` +
    `const f=${own.join(':')}:/^${oneOf(any)}$/i;` +
    `return !/[\\\\\\x00-\\x1f\\x7f@<>{};]|\\/\\*/.test(v)&&/^[a-zA-Z0-9#.,%+\\-*/()!\\s'"_]+$/.test(v)&&[...v.matchAll(/([a-z0-9_-]*)\\(/gi)].every((m)=>f.test(m[1]))}`
  );
}

// The styles of a page belong to gesso-core, like its blocks.
export function styleGrammar(): Plugin {
  const modules: Record<string, () => string> = {
    'virtual:styles': check,
    /** What stands around the class of a block in a state, in the order a published page has them. */
    'virtual:styles/states': () => `export default ${JSON.stringify(states.map(({ id, before = '', after = '' }) => [id, before, after]))}`,
    /** Which states there are for which blocks, and which properties each takes. */
    'virtual:styles/all': () =>
      `export const props=${JSON.stringify(Object.fromEntries(styles.map(([name, { states: on, value, theme, px }]) => [name, { states: on, value, theme, px }])))};` +
      `export const states=${JSON.stringify(Object.fromEntries(states.map(({ id, on, only, also }) => [id, { on, only, also }])))}`,
  };
  return {
    name: 'style-grammar',
    resolveId: (id) => (Object.hasOwn(modules, id) ? '\0' + id : undefined),
    load: (id) => modules[id.slice(1)]?.(),
  };
}
