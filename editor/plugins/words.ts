import { parseSync, type Plugin } from 'vite';

/**
 * Puts the texts of one language into the code that shows them. `t('pages.Site.save')`
 * becomes `"Save"` and `t('pages.Site.left', { count })` a template string, so a build
 * holds no catalogue and looks nothing up. Another language is another build.
 *
 * In JSX, what is filled in may be an element: `<p>{t('auth.Account.name', { name: <b>{user}</b> })}</p>`.
 */

/** A message is a text, or one for each plural form of what is called `count` in it. */
export type Message = string | Record<string, string>;
export type Words = Record<string, Message>;

type Node = { type: string; start: number; end: number; [key: string]: unknown };

const HOLE = /\{([a-zA-Z]\w*)\}/;

/** `Hi {name}!` → `['Hi ', { name: 'name' }, '!']`. Only what is in `names` is a place to fill in. */
export function pieces(message: string, names: readonly string[]): (string | { name: string })[] {
  return message
    .split(new RegExp(HOLE, 'g'))
    .map((part, at) => (at % 2 ? (names.includes(part) ? { name: part } : `{${part}}`) : part))
    .filter((part) => part !== '');
}

const quoted = (text: string) => JSON.stringify(text).replaceAll('\u2028', '\\u2028').replaceAll('\u2029', '\\u2029');
const inTemplate = (text: string) => text.replace(/[\\`]|\$(?=\{)/g, '\\$&').replaceAll('\n', '\\n');

export function fillIn(file: string, code: string, words: Words, language = 'en'): string {
  if (!/\bt\(\s*['"]/.test(code)) return code;
  const { program, errors } = parseSync(file, code);
  if (errors.length) return code; // Vite says it better.
  const fail = (node: Node, why: string): never => {
    throw new Error(`${file}:${code.slice(0, node.start).split('\n').length}: ${why}`);
  };

  /** The code from `start` to `end`, with the calls inside replaced. */
  const between = (node: Node, start = node.start, end = node.end, child = false): string => {
    const edits: { start: number; end: number; code: string }[] = [];
    const look = (at: unknown, inChild: boolean, top = false): void => {
      if (Array.isArray(at)) return at.forEach((one) => look(one, inChild));
      if (!at || typeof at !== 'object' || typeof (at as Node).type !== 'string') return;
      const here = at as Node;
      if (here.type === 'ImportDeclaration' && isCatalogue(here)) return void edits.push({ start: here.start, end: here.end, code: '' });
      if (!top || here !== node) {
        const container = here.type === 'JSXExpressionContainer' && inChild ? (here.expression as Node) : undefined;
        if (container && isCall(container)) return void edits.push({ start: here.start, end: here.end, code: call(container, true) });
        if (isCall(here)) return void edits.push({ start: here.start, end: here.end, code: call(here, false) });
      }
      for (const [key, value] of Object.entries(here)) if (value && typeof value === 'object') look(value, key === 'children' && /^JSX(Element|Fragment)$/.test(here.type));
    };
    look(node, child, true);
    let out = '';
    let from = start;
    for (const edit of edits.sort((a, b) => a.start - b.start)) {
      out += code.slice(from, edit.start) + edit.code;
      from = edit.end;
    }
    return out + code.slice(from, end);
  };
  const isCatalogue = (node: Node) => /(^|\/)words$/.test((node.source as { value: string }).value) && (node.specifiers as { local: { name: string } }[]).every((one) => one.local.name === 't');
  const isCall = (node: Node) => node.type === 'CallExpression' && (node.callee as { name?: string }).name === 't';

  const call = (node: Node, child: boolean): string => {
    const [first, second] = node.arguments as Node[];
    if (first?.type !== 'Literal') return fail(node, 'the name of a text has to stand here as it is');
    const key = String(first.value);
    const message = words[key];
    if (message === undefined) return fail(node, `there is no text "${key}" in src/words/${language}`);
    if (second && second.type !== 'ObjectExpression') return fail(node, `what is filled in to "${key}" has to be listed here`);
    const given = new Map<string, Node>();
    for (const property of (second?.properties ?? []) as Node[]) {
      const name = (property.key as { name?: string } | undefined)?.name;
      if (!name || property.type !== 'Property') return fail(node, `what is filled in to "${key}" has to be listed here`);
      given.set(name, property.value as Node);
    }
    const fill = (text: string): string => {
      const parts = pieces(text, [...given.keys()]);
      for (const name of given.keys())
        if (typeof message === 'string' && !parts.some((part) => typeof part === 'object' && part.name === name)) fail(node, `"${key}" has no place for {${name}}`);
      if (child) {
        return parts
          .map((part) => {
            if (typeof part === 'object') {
              const value = given.get(part.name)!;
              const inner = value.type.startsWith('JSX') ? between(value, value.start, value.end, true) : '';
              return inner || `{${isCall(value) ? call(value, false) : between(value)}}`;
            }
            // As JSX text it joins what stands beside it.
            return /^\S(.*\S)?$/.test(part) && !/[{}<>&\\\n]/.test(part) ? part : `{${quoted(part)}}`;
          })
          .join('');
      }
      if (parts.every((part) => typeof part === 'string')) return quoted(parts.join(''));
      return (
        '`' +
        parts
          .map((part) => {
            if (typeof part === 'string') return inTemplate(part);
            const value = given.get(part.name)!;
            if (value.type.startsWith('JSX')) return fail(value, `"${key}" can hold an element only between the tags of another`);
            return '${' + (isCall(value) ? call(value, false) : between(value)) + '}';
          })
          .join('') +
        '`'
      );
    };
    if (typeof message === 'string') return fill(message);
    const count = given.get('count');
    if (!count) return fail(node, `"${key}" depends on how many there are, so it needs "count"`);
    const forms = Object.entries(message).filter(([form]) => form !== 'other');
    const amount = isCall(count) ? call(count, false) : between(count);
    const test = (form: string) => (language === 'en' ? `(${amount}) === 1` : `new Intl.PluralRules(${quoted(language)}).select(${amount}) === ${quoted(form)}`);
    const wrap = (text: string) => (child ? `<>${text}</>` : text);
    const chosen = forms.map(([form, text]) => `${test(form)} ? ${wrap(fill(text))} : `).join('') + wrap(fill(message.other ?? ''));
    return child ? `{${chosen}}` : `(${chosen})`;
  };

  return between(program as unknown as Node, 0, code.length);
}

type Files = { readdirSync(dir: string): string[]; readFileSync(file: string, encoding: 'utf8'): string };

/** Every text of a language by its whole name. What it lacks is taken from English. */
export function readWords(fs: Files, dir: string, language: string): Words {
  const read = (lang: string): Words =>
    Object.fromEntries(
      fs
        .readdirSync(`${dir}/${lang}`)
        .filter((file) => file.endsWith('.json'))
        .flatMap((file) => Object.entries(JSON.parse(fs.readFileSync(`${dir}/${lang}/${file}`, 'utf8')) as Words).map(([key, text]) => [`${file.slice(0, -5)}.${key}`, text])),
    );
  return language === 'en' ? read('en') : { ...read('en'), ...read(language) };
}

export function wordCatalogue(fs: Files, dir: string, language = 'en'): Plugin {
  let words: Words = {};
  return {
    name: 'word-catalogue',
    enforce: 'pre',
    buildStart() {
      words = readWords(fs, dir, language);
    },
    transform: {
      filter: { id: { include: /\/src\/.*\.tsx?$/, exclude: /\.test\.tsx?$/ } },
      handler: (code, id) => {
        const filled = fillIn(id.replace(/\?.*$/, ''), code, words, language);
        return filled === code ? undefined : { code: filled, map: null };
      },
    },
    handleHotUpdate({ file, server }) {
      if (!file.startsWith(dir) || !file.endsWith('.json')) return;
      words = readWords(fs, dir, language);
      server.moduleGraph.invalidateAll();
      server.ws.send({ type: 'full-reload' });
      return [];
    },
  };
}
