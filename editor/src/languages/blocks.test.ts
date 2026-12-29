// @vitest-environment jsdom
import { expect, it } from 'vitest';
import { drawn, isBlank, lacking, withBlocks } from './blocks';

const picture = (nr: number) => `<img src="/media/${`${nr}`.repeat(64)}.jpg" alt="">`;
const figure = (nr: number) => `<figure>${picture(nr)}</figure>`;
const button = (at: string, words: string) => `<p data-button="filled"><a href="${at}">${words}</a></p>`;

it('counts the blocks like the server', () => {
  // The same as in gesso-core/src/languages.rs.
  const original = '<p>Hello, see <a href="/media/ab.pdf">the plan</a></p>'
    + '<ul data-gallery="3"><li><figure><img src="/media/a.jpg" alt=""></figure></li>'
    + '<li><figure><a href="/media/b.jpg"><img src="/media/b.jpg" alt=""></a></figure></li></ul>'
    + '<figure><a href="/media/cd.pdf">Plan</a></figure>'
    + '<p data-button="filled"><a href="/">Go</a></p><table><tbody></tbody></table>';
  expect(lacking(original, '<p>Olá</p>')).toEqual([['gallery', 1], ['picture', 2], ['button', 1], ['file', 1], ['table', 1]]);
  expect(lacking(original, original)).toEqual([]);
  expect(lacking('<p>a</p>', original)).toEqual([]);
});

it('puts a block where the original has it', () => {
  const original = `${figure(1)}<p>One</p>${button('/a', 'A')}<h2>Two</h2>${figure(2)}`;
  expect(withBlocks(original, '<p>Um</p><h2>Dois</h2>')).toBe(`${figure(1)}<p>Um</p>${button('/a', 'A')}<h2>Dois</h2>${figure(2)}`);
  // The picture that is there stays the only one of its kind.
  expect(withBlocks(original, `<p>Um</p><h2>Dois</h2>${figure(2)}`)).toBe(`${figure(1)}<p>Um</p>${button('/a', 'A')}<h2>Dois</h2>${figure(2)}`);
  // Fewer paragraphs than the original has.
  expect(withBlocks(original, '<p>Um</p>')).toBe(`${figure(1)}<p>Um</p>${button('/a', 'A')}${figure(2)}`);
});

it('brings no words along with a picture that stands in a sentence', () => {
  expect(withBlocks(`<p>Look ${picture(1)} here</p>`, '<p>Veja</p>')).toBe(`<p>Veja</p>${figure(1)}`);
});

it('leaves a button that leads to the translated page alone', () => {
  const original = `<p>x</p>${button('/a', 'A')}${button('/b', 'B')}`;
  expect(withBlocks(original, `<p>y</p>${button('/pt/a', 'Á')}${button('/pt/b', 'Bê')}`)).toBe(`<p>y</p>${button('/pt/a', 'Á')}${button('/pt/b', 'Bê')}`);
});

it('knows an empty text', () => {
  expect(['', '<p></p>', '<p><br></p>', ' '].map(isBlank)).toEqual([true, true, true, true]);
  expect([figure(1), '<p>a</p>', '<hr>'].map(isBlank)).toEqual([false, false, false]);
});

it('draws a card for what another service has, and loads nothing from there', () => {
  const shown = drawn('<figure data-embed="https://www.youtube.com/watch?v=dQw4w9WgXcQ"><figcaption>x</figcaption></figure>');
  expect(shown).toContain('<div class="lang-embed">YouTube video</div>');
  expect(shown).not.toContain('youtube.com');
});
