import { parseSync, type Plugin } from 'vite';

/**
 * Puts the texts of one language into the code that shows them. `t('pages.Site.save')`
 * becomes `"Save"` and `t('pages.Site.left', { count })` a template string, so a build
 * holds no catalogue and looks nothing up. Another language is another build: src/words/languages.ts
 * lists them, and scripts/languages.mjs builds them. Its dates and numbers follow it as well.
 *
 * In JSX, what is filled in may be an element: `<p>{t('auth.Account.name', { name: <b>{user}</b> })}</p>`.
 */

/** A message is a text, or one for each plural form of what is called `count` in it. */
export type Message = string | Record<string, string>;
export type Words = Record<string, Message>;
/** In a language other than English: the English text that was translated, and the translation. */
export type Translated = Record<string, [english: Message, own: Message]>;

/** Says in which language dates, numbers and lists are written. See `localeModule`. */
const LOCALE = 'virtual:locale';
const SERVER = 'virtual:server-words';
const LOOK = 'virtual:look-words';
const ENTRIES = 'virtual:entry-words';
const STYLES = 'virtual:style-words';
const FORMATS = /^(DateTimeFormat|NumberFormat|RelativeTimeFormat|ListFormat|DisplayNames|Segmenter)$/;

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
  const other = language !== 'en';
  if (!/\bt\(\s*['"]/.test(code) && !(other && /\bIntl\.|\.toLocale/.test(code))) return code;
  const { program, errors } = parseSync(file, code);
  if (errors.length) return code; // Vite says it better.
  const fail = (node: Node, why: string): never => {
    throw new Error(`${file}:${code.slice(0, node.start).split('\n').length}: ${why}`);
  };

  let located = false;
  /** What a call leaves to the browser, as in `n.toLocaleString()`, or writes the English way: the place for the language. */
  const locale = (node: Node): { start: number; end: number; code: string } | undefined => {
    const callee = node.callee as (Node & { object: Node & { name?: string }; property: { name?: string } }) | undefined;
    if (!other || callee?.type !== 'MemberExpression') return;
    const name = callee.property.name ?? '';
    const [first] = node.arguments as (Node & { name?: string; value?: unknown })[];
    const open = !first || first.name === 'undefined';
    const wanted = /^toLocale(String|DateString|TimeString)$/.test(name) ? open : callee.object.name === 'Intl' && FORMATS.test(name) && !!first && (open || (name === 'ListFormat' && String(first.value).startsWith('en')));
    if (!wanted) return;
    located = true;
    return first ? { start: first.start, end: first.end, code: 'inLocale' } : { start: node.end - 1, end: node.end - 1, code: 'inLocale' };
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
      if (here.type === 'CallExpression' || here.type === 'NewExpression') {
        const place = locale(here);
        if (place) edits.push(place);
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
    const test = (form: string) => (/^(en|es|pt)\b/.test(language) ? `(${amount}) === 1` : `new Intl.PluralRules(${quoted(language)}).select(${amount}) === ${quoted(form)}`);
    const wrap = (text: string) => (child ? `<>${text}</>` : text);
    const chosen = forms.map(([form, text]) => `${test(form)} ? ${wrap(fill(text))} : `).join('') + wrap(fill(message.other ?? ''));
    return child ? `{${chosen}}` : `(${chosen})`;
  };

  const filled = between(program as unknown as Node, 0, code.length);
  return located ? `import { inLocale } from '${LOCALE}';\n${filled}` : filled;
}

type Files = { readdirSync(dir: string): string[]; readFileSync(file: string, encoding: 'utf8'): string };

/** Every text of a language by its whole name. What it lacks is taken from English, and so is what no longer fits it. */
export function readWords(fs: Files, dir: string, language: string): Words {
  const read = <T,>(lang: string): [string, T][] =>
    fs
      .readdirSync(`${dir}/${lang}`)
      .filter((file) => file.endsWith('.json') && !BY_ENGLISH.test(file))
      .flatMap((file) => Object.entries(JSON.parse(fs.readFileSync(`${dir}/${lang}/${file}`, 'utf8')) as Record<string, T>).map(([key, text]): [string, T] => [`${file.slice(0, -5)}.${key}`, text]));
  const words: Words = Object.fromEntries(read<Message>('en'));
  if (language !== 'en') for (const [key, [, own]] of read<Translated[string]>(language)) if (key in words && sameHoles(words[key], own)) words[key] = own;
  return words;
}

/** Two files of a language go by the English text: `names.json` has blocks, sections and icons, `server.json` what the server says. */
export const BY_ENGLISH = /^(names|server)\.json$/;

/** Names in the language, for those that have one. */
export function readNames(fs: Files, dir: string, language: string): (english: string) => string {
  const names: Record<string, string> = language === 'en' ? {} : JSON.parse(fs.readFileSync(`${dir}/${language}/names.json`, 'utf8'));
  return (english) => names[english] ?? english;
}

const forms = (message: Message) => (typeof message === 'string' ? [message] : Object.values(message));
const holes = (text: string) => (text.match(new RegExp(HOLE, 'g')) ?? []).sort().join();
/** Whether two texts have the same places to fill in, and the same way to count. */
export function sameHoles(one: Message, two: Message): boolean {
  if (typeof one !== typeof two) return false;
  const all = (message: Message) => [...new Set(forms(message).flatMap((text) => text.match(new RegExp(HOLE, 'g')) ?? []))].sort().join();
  return typeof one === 'string' ? holes(one) === holes(two as string) : all(one) === all(two);
}

/** What the server fills in may be left out: its small words, "is" or "are", have no place in another language. */
export const fewerHoles = (one: string, two: unknown): boolean =>
  typeof two === 'string' && (two.match(new RegExp(HOLE, 'g')) ?? []).every((hole) => one.includes(hole));

/** The names of colours, sizes, styles and fonts that every site has. They are stored in English. */
function lookNames(fs: Files, crates: string): string[] {
  const design = JSON.parse(fs.readFileSync(`${crates}/gesso-core/src/design.json`, 'utf8')) as Record<string, { name: string }[]>;
  const fonts = JSON.parse(fs.readFileSync(`${crates}/gesso-render/src/theme-fonts.json`, 'utf8')) as { label: string }[];
  return [...new Set([...Object.values(design).flatMap((list) => list.map(({ name }) => name)), ...fonts.map(({ label }) => label)])];
}

/** What blocks, ready-made sections and templates call their entries, such as `price`. Stored in English too. */
export function entryWords(fs: Pick<Files, 'readFileSync' | 'readdirSync'>, root: string): string[] {
  const core = `${root}/crates/gesso-core/src`;
  const files = [`${core}/blocks.json`, `${core}/sections.json`, ...fs.readdirSync(`${root}/templates`).filter((file) => file.endsWith('.json')).map((file) => `${root}/templates/${file}`)];
  return [...new Set(files.flatMap((file) => [...fs.readFileSync(file, 'utf8').matchAll(/"repeats": *"([^"]+)"/g)].map(([, word]) => word!)))].sort();
}

/** `font-size` → `Font size`, as describe.ts says it. */
export const styleNames = (fs: Pick<Files, 'readFileSync'>, crates: string): string[] =>
  Object.keys(JSON.parse(fs.readFileSync(`${crates}/gesso-core/src/styles.json`, 'utf8')) as object).map((key) => key[0].toUpperCase() + key.slice(1).replaceAll('-', ' '));

/** People in the same language write dates in more than one way, so the first way of the browser that fits is taken. */
const localeModule = (language: string) =>
  `export const inLocale = navigator.languages.find((one) => one.split('-')[0] === ${quoted(language.split('-')[0])}) ?? ${quoted(language)};`;

export function wordCatalogue(fs: Files, dir: string, language = 'en'): Plugin {
  let words: Words = {};
  let name = (english: string) => english;
  const read = () => {
    words = readWords(fs, dir, language);
    name = readNames(fs, dir, language);
  };
  return {
    name: 'word-catalogue',
    enforce: 'pre',
    buildStart: read,
    resolveId: (id) => (id === LOCALE || id === SERVER || id === LOOK || id === STYLES || id === ENTRIES ? '\0' + id : undefined),
    load: (id) =>
      id === '\0' + LOCALE ? localeModule(language)
        : id === '\0' + SERVER ? `export default ${language === 'en' ? '{}' : fs.readFileSync(`${dir}/${language}/server.json`, 'utf8')};`
          : id === '\0' + LOOK ? `export default ${JSON.stringify(language === 'en' ? {} : Object.fromEntries(lookNames(fs, `${dir}/../../../crates`).map((one) => [one, name(one)]).filter(([one, own]) => one !== own)))};`
            : id === '\0' + STYLES ? `export default ${JSON.stringify(language === 'en' ? {} : Object.fromEntries(styleNames(fs, `${dir}/../../../crates`).map((one) => [one, name(one)])))};`
              : id === '\0' + ENTRIES ? `export default ${JSON.stringify(language === 'en' ? {} : Object.fromEntries(entryWords(fs, `${dir}/../../..`).map((one) => [one, name(one)]).filter(([one, own]) => one !== own)))};`
                : undefined,
    // The first page has no script yet that could say it, so its texts stand in the document.
    transformIndexHtml: {
      order: 'pre',
      handler: (html) => (language === 'en' ? html : html.replace('<html lang="en">', `<html lang="${language}">`).replace(/>([^<>]*\p{L}[^<>]*)</gu, (_, text: string) => `>${text.replace(text.trim(), name(text.trim()))}<`)),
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
      read();
      server.moduleGraph.invalidateAll();
      server.ws.send({ type: 'full-reload' });
      return [];
    },
  };
}
