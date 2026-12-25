import { describe, expect, it } from 'vitest';
import { fillIn, readWords } from './words.ts';

const words = {
  'a.save': 'Save',
  'a.hi': 'Hi {name}, {b} is `new` for ${5}',
  'a.left': { one: '{count} page left', other: '{count} pages left' },
};
const fill = (code: string, language?: string) => fillIn('/src/a.tsx', code, words, language).trim();

describe('texts in the code', () => {
  it('stand where they are shown, without a catalogue', () => {
    expect(fill(`import { t } from '../words';\nconst a = t('a.save');`)).toBe('const a = "Save";');
    expect(fill(`import { t, other } from '../words';`)).toContain('other');
    expect(fill(`x = <b title={t('a.save')}>{t('a.save')}</b>`)).toBe('x = <b title={"Save"}>Save</b>');
  });

  it('take what is filled in, elements between tags too', () => {
    expect(fill(`x = t('a.hi', { name, b: t('a.save') })`)).toBe('x = `Hi ${name}, ${"Save"} is \\`new\\` for \\${5}`');
    expect(fill(`x = <p>{t('a.hi', { name: <i>{who}</i>, b: n + 1 })}</p>`)).toContain('<i>{who}</i>');
    expect(() => fill(`x = t('a.hi', { name: <i>{who}</i>, b: 1 })`)).toThrow('only between the tags');
  });

  it('follow the number in every language', () => {
    const count = (code: string, n: number) => new Function('n', `return ${code.replace('x = ', '')}`)(n);
    const code = `x = t('a.left', { count: n })`;
    expect([1, 2].map((n) => count(fill(code), n))).toEqual(['1 page left', '2 pages left']);
    expect(count(fill(code, 'pt'), 1)).toBe('1 page left');
    expect(() => fill(`x = t('a.left')`)).toThrow('needs "count"');
  });

  it('stop the build when one is missing or has no place for what is filled in', () => {
    expect(() => fill(`\nx = t('a.nothing')`)).toThrow('/src/a.tsx:2: there is no text "a.nothing"');
    expect(() => fill(`x = t('a.save', { name })`)).toThrow('no place for {name}');
  });

  it('leave dates, numbers and lists to the language, and English as it was', () => {
    const code = 'x = [n.toLocaleString(), n.toLocaleString(undefined, more), new Intl.DateTimeFormat(undefined, { day }), new Intl.ListFormat("en-GB")]';
    expect(fill(code)).toBe(code);
    expect(fill(code, 'es')).toBe(
      "import { inLocale } from 'virtual:locale';\nx = [n.toLocaleString(inLocale), n.toLocaleString(inLocale, more), new Intl.DateTimeFormat(inLocale, { day }), new Intl.ListFormat(inLocale)]",
    );
    const kept = 'x = [Intl.DateTimeFormat(), new Intl.DateTimeFormat("en-US"), d.toLocaleString("de"), s.toLocaleUpperCase()]';
    expect(fill(kept, 'es')).toBe(kept);
    expect(fill(`x = t('a.save', {}) + t('a.hi', { name: n.toLocaleString(), b: 1 })`, 'es')).toContain('${n.toLocaleString(inLocale)}');
  });

  it('are English where a language has none yet', () => {
    const files: Record<string, string> = { '/w/en/a.json': '{"save":"Save","stop":"Stop","hi":"Hi {name}"}', '/w/pt/a.json': '{"save":["Save","Salvar"],"hi":["Hi","Oi"]}', '/w/pt/names.json': '{"Save":"no"}' };
    const fs = {
      readdirSync: (dir: string) => Object.keys(files).filter((file) => file.startsWith(`${dir}/`)).map((file) => file.slice(dir.length + 1)),
      readFileSync: (file: string) => files[file] ?? '',
    };
    expect(readWords(fs, '/w', 'pt')).toEqual({ 'a.save': 'Salvar', 'a.stop': 'Stop', 'a.hi': 'Hi {name}' });
  });
});
