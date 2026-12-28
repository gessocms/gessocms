// @vitest-environment jsdom
import { NodeSelection, TextSelection } from 'prosemirror-state';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { blocksFor } from './blocks';
import { insertButton, insertPictures, moveBlock, removeAt, setAttrs, takeOut } from './commands';
import { parse, serialize } from './html';
import { partAt } from './PartBar';
import { editor, run, type Editor } from './testing';
import { Uploads, type Picture } from './uploads';

const src = (n: string) => `/media/${n.repeat(64)}.jpg`;
const html = (e: Editor) => serialize(e.view.state.doc);
const blocks = blocksFor({ upload: null, library: null, pictures: null, embed: () => {}, button: () => {} });
const open = (value = '') => editor(value, { blocks: () => blocks });
const add = (e: Editor, word: string) => {
  e.type(`/${word}`);
  e.press('Enter');
};
const shown = (n: string, alt = '') => `<li><figure><img src="${src(n)}" alt="${alt}"></figure></li>`;
/** Select the picture whose address has `n` in it. */
const pick = (e: Editor, n: string) => {
  e.view.state.doc.descendants((node, pos) => {
    if (node.attrs.src === src(n)) e.view.dispatch(e.view.state.tr.setSelection(NodeSelection.create(e.view.state.doc, pos)));
  });
};

beforeAll(() => {
  Element.prototype.scrollIntoView ??= () => {};
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});

describe('a callout', () => {
  it('is a box to write in, and Enter on an empty line leaves it', () => {
    const e = open();
    add(e, 'callout');
    e.type('Mind the gap');
    e.press('Enter');
    e.press('Enter');
    e.type('After');
    expect(html(e)).toBe('<aside data-tone="note"><p>Mind the gap</p></aside><p>After</p>');
  });

  it('goes around the line with the cursor, changes what it is for, and lets its text go again', () => {
    const e = open('<p>One</p><p>Two</p>');
    e.select('Two');
    e.type(' ');
    add(e, 'warning');
    const { pos } = partAt(e.view.state)!;
    run(e.view, setAttrs(pos, { tone: 'warning' }));
    expect(html(e)).toBe('<p>One</p><aside data-tone="warning"><p>Two</p></aside>');
    run(e.view, takeOut(pos));
    e.type('!');
    expect(html(e)).toBe('<p>One</p><p>Two !</p>');
  });
});

describe('text that folds out', () => {
  it('starts in its line, and Enter goes on in what it opens', () => {
    const e = open('<p>Before</p>');
    e.select('Before');
    e.press('Enter');
    add(e, 'fold');
    e.type('How long?');
    e.press('Enter');
    e.type('An hour');
    expect(html(e)).toBe('<p>Before</p><details><summary>How long?</summary><p>An hour</p></details>');
    e.press('Enter');
    e.press('Enter');
    e.type('After');
    expect(html(e)).toBe('<p>Before</p><details><summary>How long?</summary><p>An hour</p></details><p>After</p>');
  });

  it('loses no word to Backspace', () => {
    const e = open('<details><summary>Line</summary><p>Text</p></details>');
    const start = (words: string) => {
      e.select(words, words);
      const { from } = e.view.state.selection;
      e.view.dispatch(e.view.state.tr.setSelection(TextSelection.create(e.view.state.doc, from)));
    };
    start('Text');
    e.press('Backspace');
    expect(html(e)).toBe('<details><summary>Line</summary><p>Text</p></details>');
    e.type('!');
    expect(html(e)).toBe('<details><summary>Line!</summary><p>Text</p></details>');
    start('Line');
    e.press('Backspace');
    expect(html(e)).toBe('<p>Line!</p><p>Text</p>');
  });

  it('is read with one line at its start, whatever is there', () => {
    const again = (value: string) => serialize(parse(value));
    expect(again('<details><p>a</p></details>')).toBe('<details><summary></summary><p>a</p></details>');
    expect(again('<details><p>a</p><summary><h3>b</h3></summary><summary>c</summary></details>')).toBe('<details><summary>b</summary><p>a</p><p>c</p></details>');
    expect(again('<summary>a</summary>')).toBe('<p>a</p>');
  });
});

describe('a button', () => {
  it('is a line of its own with one link', () => {
    const e = open('<p>Come in</p>');
    e.select('Come in');
    run(e.view, insertButton({ href: '/order' }, 'Order'));
    e.select('Order');
    e.type(' now');
    const { pos } = partAt(e.view.state)!;
    run(e.view, setAttrs(pos, { look: 'outline' }));
    e.press('Enter');
    e.type('After');
    expect(html(e)).toBe('<p>Come in</p><p data-button="outline"><a href="/order">Order now</a></p><p>After</p>');
    run(e.view, takeOut(pos));
    expect(html(e)).toBe('<p>Come in</p><p><a href="/order">Order now</a></p><p>After</p>');
  });

  it('is not saved without words, and a line with more than a link is none', () => {
    const e = open('<p>a</p><p data-button="filled"><a href="/x">b</a></p>');
    e.select('b', 'b');
    e.view.dispatch(e.view.state.tr.deleteSelection());
    expect(html(e)).toBe('<p>a</p>');
    expect(serialize(parse('<p data-button="filled">See <a href="/x">this</a></p>'))).toBe('<p>See <a href="/x">this</a></p>');
  });
});

describe('a gallery', () => {
  it('takes several pictures, and more of them behind the last', () => {
    const e = open('<p>Before</p>');
    e.select('Before');
    run(e.view, insertPictures([{ src: src('a'), alt: 'One' }, { src: src('b') }]));
    run(e.view, insertPictures([{ src: src('c') }]));
    expect(html(e)).toBe(`<p>Before</p><ul data-gallery="3">${shown('a', 'One')}${shown('b')}${shown('c')}</ul>`);
    expect(run(e.view, insertPictures([]))).toBe(false);
  });

  it('moves a picture inside it, and goes with its last one', () => {
    const e = open(`<ul data-gallery="2">${shown('a')}${shown('b')}</ul><p>After</p>`);
    pick(e, 'b');
    expect(run(e.view, moveBlock(1))).toBe(false);
    run(e.view, moveBlock(-1));
    expect(html(e)).toBe(`<ul data-gallery="2">${shown('b')}${shown('a')}</ul><p>After</p>`);
    run(e.view, removeAt(e.view.state.selection.from));
    pick(e, 'a');
    run(e.view, removeAt(e.view.state.selection.from));
    expect(html(e)).toBe('<p>After</p>');
  });

  it('goes on after it from a caption', () => {
    const e = open(`<ul data-gallery="2"><li><figure><img src="${src('a')}" alt=""><figcaption>One</figcaption></figure></li>${shown('b')}</ul>`);
    e.select('One');
    e.press('Enter');
    e.type('After');
    expect(html(e)).toMatch(/One<\/figcaption><\/figure><\/li><li>.*<\/ul><p>After<\/p>$/);
  });

  it('saves no picture before it is in the library, and keeps its caption', async () => {
    let done = (_: Picture) => {};
    const send = vi.fn(() => new Promise<Picture>((resolve) => (done = resolve)));
    const uploads = new Uploads(send, () => {});
    const e = editor(`<ul data-gallery="3">${shown('a')}</ul>`, { uploads });
    pick(e, 'a');
    const upload = uploads.add(new File(['x'], 'b.jpg', { type: 'image/jpeg' }));
    run(e.view, insertPictures([{ upload }]));
    e.view.dispatch(e.view.state.tr.insertText('Mine', e.view.state.selection.from + 1));
    expect(html(e)).toBe(`<ul data-gallery="3">${shown('a')}</ul><p>Mine</p>`);
    done({ src: src('b'), alt: 'B', width: 0, height: 0 });
    await vi.waitFor(() => expect(html(e)).toContain(`alt="B"><figcaption>Mine</figcaption></figure></li></ul>`));
    expect(html(e)).not.toContain('<p>');
  });

  it('is an ordinary list when something else is in it', () => {
    expect(serialize(parse(`<ul data-gallery="3">${shown('a')}<li>words</li></ul>`))).toBe(`<ul><li><figure><img src="${src('a')}" alt=""></figure></li><li>words</li></ul>`);
    expect(serialize(parse(`<ul data-gallery="99">${shown('a')}</ul>`))).toContain('data-gallery="5"');
  });
});
