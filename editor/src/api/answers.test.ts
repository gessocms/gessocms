import { afterEach, describe, expect, it, vi } from 'vitest';
import pt from '../words/pt-BR/server.json' with { type: 'json' };

vi.mock('virtual:server-words', () => ({ default: pt }));
const { inOwnWords, inWords, patterns } = await import('./answers');
const { answered, asSaid } = await import('./said');

const answer = (body: unknown, type = 'application/json') => new Response(JSON.stringify(body), { headers: { 'content-type': type } });
afterEach(() => vi.restoreAllMocks());

describe('what the server says', () => {
  it('is said in the language of the build, with what is filled in', () => {
    expect(inOwnWords('Reload to see newer site changes.')).toBe('Recarregue para ver as alterações mais novas do site.');
    expect(inOwnWords('There is no field "Preis and more".')).toBe('Não existe o campo “Preis and more”.');
    expect(inOwnWords('Anna changed “Home” in the meantime.')).toBe('Anna mudou “Home” enquanto isso.');
    expect(inOwnWords('You changed “Home” in the meantime. Look at it again before it goes online.')).toBe('Você mudou “Home” enquanto isso. Olhe de novo antes de colocar no ar.');
  });

  it('keeps a name with spaces whole in front of “is” and “are”', () => {
    expect(inOwnWords('“Flowers from the shop” is hard to read against the color behind.')).toBe('“Flowers from the shop”: leitura difícil sobre a cor de trás.');
    expect(inOwnWords('In dark mode, “Open now” and “Call us” are hard to read against the color behind.')).toBe('No modo escuro, “Open now” and “Call us”: leitura difícil sobre a cor de trás.');
    expect(inOwnWords('“About us” is not published yet. Visitors do not see it here until you publish it too.')).toContain('“About us”');
  });

  it('puts lists and numbers together again', () => {
    // What the catalogue says is English here, as in every test.
    expect(inOwnWords('Still from the example: the phone number, 3 prices and 1 picture.')).toBe('Ainda do exemplo: o telefone, 3 prices and 1 picture.');
    expect(inOwnWords('The layout links to missing pages (/a/, /b/ and 2 more) and unpublished pages (/c/).')).toBe(
      'O layout tem links para páginas que não existem (/a/, /b/ and 2 more) e páginas não publicadas (/c/).',
    );
  });

  it('writes a day the way the language does, and reads sentences in a list', () => {
    const known = 'Everything in this export is on the site already, since the import of 25 December 2026.';
    const read = inOwnWords(known);
    expect(read).toContain('desde a importação de ');
    expect(read).toMatch(/2026\.$/);
    expect(read).not.toContain('December');
    expect(inOwnWords('It was set for 3 Jul 2030, 0:04 Lisbon time.')).toMatch(/^Estava marcado para .*2030.*04.* Lisbon time\.$/);
    expect(inWords({ problems: [known, 'Salt'] }, '/api/editor/imports/1')).toEqual({ problems: [read, 'Salt'] });
    // The answer is only read through when something in it can be a sentence.
    return answered(async () => answer({ problems: [known] }))('/api/editor/plans/1').then(async (res) => expect(await res.json()).toEqual({ problems: [read] }));
  });

  it('says what stands under “Look at this first”, and a note that no app gave', async () => {
    const said = (await answered(async () => answer({
      note: 'New page: Pricing',
      docs: [{ problems: ['6 texts and 3 prices are still from an example: “Ana”, “Bo”.', '/jobs is no page of this site yet.', 'There is no "whisper" in the design of this site.'] }],
    }))('/api/editor/sites/s/changes/ch_1').then((res) => res.json())) as { note: string; docs: { problems: string[] }[] };
    expect(said.note).toBe('Página nova: Pricing');
    expect(said.docs[0]!.problems).toEqual(['Ainda vêm de um exemplo: 6 texts and 3 prices: “Ana”, “Bo”.', '/jobs ainda não é uma página deste site.', 'Não existe “whisper” no design deste site.']);
    // What an app wrote for the person stays as it is.
    expect(inWords({ note: 'The file is empty.' }, '/api/editor/sites/s/changes/ch_1')).toEqual({ note: 'The file is empty.' });
  });

  it('leaves the words of people alone', () => {
    for (const text of ['Salt and pepper', 'Hello', 'Is this one still open? I would like to book a table for two.']) expect(inOwnWords(text)).toBe(text);
    expect(inOwnWords('Research and development changed “Salt and pepper” in the meantime.')).toBe('Research and development mudou “Salt and pepper” enquanto isso.');
    const page = { title: 'Blog', name: 'Before a restore', props: { text: 'The file is empty.' } };
    expect(inWords(structuredClone(page), '/api/editor/pages')).toEqual(page);
  });

  it('is read where the server names something', () => {
    expect(inWords([{ name: 'Before a restore' }, { name: 'Vor dem Umbau' }], '/api/editor/versions?page=1')).toEqual([{ name: 'Antes de uma restauração' }, { name: 'Vor dem Umbau' }]);
    expect(inWords({ findings: [{ level: 'warn', code: 'lists', title: 'Lists', message: 'x' }] }, '/api/editor/publish')).toEqual({ findings: [{ level: 'warn', code: 'lists', title: 'Listas', message: 'x' }] });
    // The same request on Home, where its kind says what became of it.
    for (const kind of ['request', 'request_back', 'request_declined']) expect(inWords({ kind, title: 'Publish "Salt" in Recipes' }, '/api/editor/sites/s/desk')).toEqual({ kind, title: 'Publicar “Salt” em Recipes' });
    expect(inWords({ kind: 'review', title: 'Publish "Salt" in Recipes' }, '/api/editor/sites/s/desk')).toEqual({ kind: 'review', title: 'Publish "Salt" in Recipes' });
    expect(inWords({ kind: 'item.create', title: 'Publish "Salt" in Recipes' }, '/api/editor/requests')).toEqual({ kind: 'item.create', title: 'Publicar “Salt” em Recipes' });
  });

  it('is known again by what the server wrote', () => {
    const own = inOwnWords('That password is not right.');
    expect(own).not.toContain('password');
    expect(asSaid(own)).toBe('That password is not right.');
    expect(asSaid('Unknown')).toBe('Unknown');
  });

  it('is never taken for a shorter text with the same beginning', () => {
    const [first] = patterns({ '{name} is a draft.': '1', '{name} is a draft. Visitors do not see it.': '2' });
    expect(first.own).toBe('2');
    // Every text finds its own pattern when something is filled in.
    const wrong = Object.entries(pt).filter(([text, own]) => /\{/.test(text) && inOwnWords(text.replace(/\{\w+\}/g, 'Xy')) !== own.replace(/\{\w+\}/g, 'Xy'));
    expect(wrong.map(([text]) => text)).toEqual([]);
  });
});

describe('answers', () => {
  it('that are no JSON, or come from somewhere else, are left alone', async () => {
    const page = answer({ message: 'The file is empty.' }, 'text/html');
    const send = vi.fn().mockResolvedValue(page);
    expect(await answered(send)('/api/editor/pages')).toBe(page);
    const other = answer({ message: 'The file is empty.' });
    send.mockResolvedValue(other);
    expect(await (await answered(send)('https://fonts.example/api')).json()).toEqual({ message: 'The file is empty.' });
  });

  it('that say nothing are read without the words of the server', async () => {
    const body = { pages: [{ title: 'Home', description: 'About us' }] };
    expect(await (await answered(vi.fn().mockResolvedValue(answer(body)))('/api/editor/pages')).json()).toEqual(body);
  });
});
