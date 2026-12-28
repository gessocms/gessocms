// @vitest-environment jsdom
import { NodeSelection, TextSelection, type Selection } from 'prosemirror-state';
import { CellSelection } from 'prosemirror-tables';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { blockKind, insertEmbed, insertMedia, insertTable, linkRange, moveBlock, setBlock, setLink, tableSize, toggleHeadingRow, toggleList, toggleQuote } from './commands';
import { find, found, matches, step, stopFinding } from './find';
import { parse, serialize } from './html';
import { schema } from './schema';
import { search, slash } from './slash';
import { blocksFor } from './blocks';
import { editor, run } from './testing';
import { Uploads, type Picture } from './uploads';
import { countWords, minutesToRead, wordsIn } from './words';

const src = (n: string) => `/media/${n.repeat(64)}.jpg`;
const html = (e: { view: { state: { doc: Parameters<typeof serialize>[0] } } }) => serialize(e.view.state.doc);
const MOD = /Mac|iP(hone|[oa]d)/.test(navigator.platform) ? { metaKey: true } : { ctrlKey: true };

beforeAll(() => {
  // Not in the test document.
  Element.prototype.scrollIntoView ??= () => {};
});

describe('writing Markdown', () => {
  it.each([
    ['# Big', '<h2>Big</h2>'],
    ['## Big', '<h2>Big</h2>'],
    ['### Middle', '<h3>Middle</h3>'],
    ['#### Small', '<h4>Small</h4>'],
    ['> Said', '<blockquote><p>Said</p></blockquote>'],
    ['- One', '<ul><li>One</li></ul>'],
    ['* One', '<ul><li>One</li></ul>'],
    ['1. One', '<ol><li>One</li></ol>'],
    ['7) Seven', '<ol start="7"><li>Seven</li></ol>'],
    ['[] Do', '<ul><li data-checked="false">Do</li></ul>'],
    ['[x] Done', '<ul><li data-checked="true">Done</li></ul>'],
    ['- [ ] Do', '<ul><li data-checked="false">Do</li></ul>'],
    ['---After', '<hr><p>After</p>'],
    ['```js x', '<pre><code class="language-javascript">x</code></pre>'],
    ['a **bold** b', '<p>a <strong>bold</strong> b</p>'],
    ['a __bold__ b', '<p>a <strong>bold</strong> b</p>'],
    ['an *it* b', '<p>an <em>it</em> b</p>'],
    ['an _it_ b', '<p>an <em>it</em> b</p>'],
    ['~~old~~ new', '<p><s>old</s> new</p>'],
    ['==this== one', '<p><mark>this</mark> one</p>'],
    ['run `x*y*z` now', '<p>run <code>x*y*z</code> now</p>'],
    ['see [this](example) as it is', '<p>see [this](example) as it is</p>'],
    ['see [this](/example) and [that](https://a.test/b)!', '<p>see <a href="/example">this</a> and <a href="https://a.test/b">that</a>!</p>'],
    ['bad [x](javascript:alert)', '<p>bad [x](javascript:alert)</p>'],
    ['go to https://a.test/b. Then', '<p>go to <a href="https://a.test/b">https://a.test/b</a>. Then</p>'],
    ['www.a.test is', '<p><a href="https://www.a.test">www.a.test</a> is</p>'],
    ['snake_case_name and 2*3*4', '<p>snake_case_name and 2*3*4</p>'],
  ])('%s', (typed, saved) => {
    const e = editor();
    e.type(typed);
    expect(html(e)).toBe(saved);
  });

  it('is left alone in code', () => {
    const e = editor('<pre><code></code></pre>');
    e.type('- **a** # b\n');
    expect(html(e)).toBe('<pre><code>- **a** # b\n</code></pre>');
  });

  it('can be taken back with Backspace', () => {
    const e = editor();
    e.type('- ');
    expect(html(e)).toBe('<ul><li></li></ul>');
    e.press('Backspace');
    expect(e.view.state.doc.textContent).toBe('- ');
  });

  it('starts code with a fence and Enter', () => {
    const e = editor();
    e.type('```py');
    e.press('Enter');
    e.type('x = 1');
    expect(html(e)).toBe('<pre><code class="language-python">x = 1</code></pre>');
  });
});

describe('keys', () => {
  it('makes lists, nests them and leaves them', () => {
    const e = editor();
    e.type('- One');
    e.press('Enter');
    e.type('Two');
    expect(e.press('Tab')).toBe(true);
    expect(html(e)).toBe('<ul><li>One<ul><li>Two</li></ul></li></ul>');
    e.press('Tab', { shiftKey: true });
    e.press('Enter');
    e.press('Enter');
    e.type('After');
    expect(html(e)).toBe('<ul><li>One</li><li>Two</li></ul><p>After</p>');
  });

  it('starts the next task undone', () => {
    const e = editor('<ul><li data-checked="true">a</li></ul>');
    e.select('a');
    e.press('Enter');
    e.type('b');
    expect(html(e)).toBe('<ul><li data-checked="true">a</li><li data-checked="false">b</li></ul>');
  });

  it('turns a heading back into text before it joins the line above', () => {
    const e = editor('<p>a</p><h2>b</h2>');
    // At the start of the second block.
    e.view.dispatch(e.view.state.tr.setSelection(TextSelection.create(e.view.state.doc, 4)));
    e.press('Backspace');
    expect(html(e)).toBe('<p>a</p><p>b</p>');
  });

  it('lets Tab out of the text where it means nothing, and after Escape anywhere', () => {
    const e = editor('<p>a</p><ul><li>b</li></ul>');
    e.select('a');
    expect(e.press('Tab')).toBe(false);
    e.select('b');
    expect(e.press('Tab')).toBe(true);
    const tab = () => {
      const event = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
      e.view.dom.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(tab()).toBe(true);
    e.press('Escape');
    expect(tab()).toBe(false);
  });

  it('goes on after a picture from its caption', () => {
    const e = editor(`<figure><img src="${src('a')}" alt=""><figcaption>One</figcaption></figure>`);
    e.select('One');
    e.press('Enter');
    e.type('Two');
    expect(html(e)).toBe(`<figure><img src="${src('a')}" alt=""><figcaption>One</figcaption></figure><p>Two</p>`);
  });

  it('moves lines and list items', () => {
    const e = editor('<p>a</p><p>b</p><ul><li>c</li><li>d</li></ul>');
    e.select('b');
    e.press('ArrowUp', { altKey: true });
    e.select('c');
    e.press('ArrowDown', { altKey: true });
    expect(html(e)).toBe('<p>b</p><p>a</p><ul><li>d</li><li>c</li></ul>');
    expect(run(e.view, moveBlock(1))).toBe(false);
    e.press('z', MOD);
    e.press('z', MOD);
    expect(html(e)).toBe('<p>a</p><p>b</p><ul><li>c</li><li>d</li></ul>');
  });

  it('walks through a table and adds a row at its end', () => {
    const e = editor('<table><tbody><tr><td>a</td><td>b</td></tr></tbody></table>');
    e.select('a');
    e.press('Tab');
    e.press('Tab');
    e.type('c');
    expect(tableSize(e.view.state)).toEqual({ rows: 2, columns: 2 });
    expect(html(e)).toBe('<table><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td><td></td></tr></tbody></table>');
  });
});

describe('blocks', () => {
  it('changes one kind of list into another and back into lines', () => {
    const e = editor('<p>a</p><p>b</p>');
    e.select('a', 'b');
    run(e.view, toggleList('tasks'));
    expect(html(e)).toBe('<ul><li data-checked="false">a</li><li data-checked="false">b</li></ul>');
    expect(blockKind(e.view.state)).toBe('tasks');
    run(e.view, toggleList('numbers'));
    expect(html(e)).toBe('<ol><li>a</li><li>b</li></ol>');
    run(e.view, toggleList('numbers'));
    expect(html(e)).toBe('<p>a</p><p>b</p>');
    run(e.view, toggleQuote());
    expect(html(e)).toBe('<blockquote><p>a</p><p>b</p></blockquote>');
    run(e.view, setBlock(schema.nodes.paragraph));
    expect(html(e)).toBe('<p>a</p><p>b</p>');
  });

  it('puts a block in an empty line, or after one with words', () => {
    const e = editor('<p>a</p>');
    e.select('a');
    run(e.view, insertEmbed('https://youtu.be/dQw4w9WgXcQ'));
    expect(e.view.state.selection).toBeInstanceOf(NodeSelection);
    // There is a line to go on writing.
    expect(e.view.state.doc.lastChild?.type.name).toBe('paragraph');
    expect(html(e)).toBe('<p>a</p><figure data-embed="https://youtu.be/dQw4w9WgXcQ"></figure>');
    const other = editor();
    run(other.view, insertMedia({ src: src('b'), alt: 'B' }));
    expect(html(other)).toBe(`<figure><img src="${src('b')}" alt="B"></figure>`);
  });

  it('is picked by a click on its picture, which would otherwise go to the caption', () => {
    const { view } = editor(`<p>a</p><figure><img src="${src('b')}" alt="B"></figure>`);
    const click = (on: Element) => {
      const event = new MouseEvent('click');
      Object.defineProperty(event, 'target', { value: on });
      return view.someProp('handleClickOn', (f) => f(view, 4, view.state.doc.nodeAt(3)!, 3, event, true));
    };
    expect(click(view.dom.querySelector('figcaption')!)).toBeFalsy();
    expect(click(view.dom.querySelector('img')!)).toBe(true);
    expect(view.state.selection).toMatchObject({ from: 3, node: { type: { name: 'figure' } } });
    expect(view.dom.querySelector('figure')!.className).toContain('is-selected');
  });

  it('has no table in a table', () => {
    const e = editor();
    run(e.view, insertTable(2, 2));
    e.type('x');
    expect(html(e)).toBe('<table><thead><tr><th>x</th><th></th></tr></thead><tbody><tr><td></td><td></td></tr></tbody></table>');
    expect(run(e.view, insertTable())).toBe(false);
  });

  it('makes the first row the heading, whichever cells are selected', () => {
    const e = editor('<table><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></tbody></table>');
    let first = 0;
    let last = 0;
    e.view.state.doc.descendants((node, pos) => {
      if (node.textContent === 'c' && node.type.name === 'table_cell') first = pos;
      if (node.textContent === 'd' && node.type.name === 'table_cell') last = pos;
    });
    e.view.dispatch(e.view.state.tr.setSelection(CellSelection.create(e.view.state.doc, first, last) as unknown as Selection));
    run(e.view, toggleHeadingRow);
    expect(html(e)).toBe('<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>c</td><td>d</td></tr></tbody></table>');
    run(e.view, toggleHeadingRow);
    expect(html(e)).toBe('<table><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></tbody></table>');
  });

  it('knows the whole link around the cursor', () => {
    const e = editor('<p>see <a href="/a">the <strong>guide</strong></a> now</p>');
    e.select('gui');
    const { from, to, link } = linkRange(e.view.state);
    expect([e.view.state.doc.textBetween(from, to), link?.href]).toEqual(['the guide', '/a']);
    run(e.view, setLink({ href: '/b', target: '_blank', rel: 'noopener' }));
    expect(html(e)).toBe('<p>see <a href="/b" rel="noopener" target="_blank">the <strong>guide</strong></a> now</p>');
    run(e.view, setLink(null));
    expect(html(e)).toBe('<p>see the <strong>guide</strong> now</p>');
    e.select('now');
    run(e.view, setLink({ href: '/c' }, 'More'));
    expect(html(e)).toBe('<p>see the <strong>guide</strong> now<a href="/c">More</a></p>');
    const spaced = editor('<p>one two three</p>');
    spaced.select(' two ', ' two ');
    run(spaced.view, setLink({ href: '/d' }));
    expect(html(spaced)).toBe('<p>one <a href="/d">two</a> three</p>');
  });
});

describe('the slash menu', () => {
  const embed = vi.fn();
  const blocks = blocksFor({ upload: null, library: null, pictures: null, embed, button: () => {} });
  const open = () => editor('', { blocks: () => blocks });

  it('opens at the start of a word, finds and runs', () => {
    const e = open();
    e.type('Hi /tab');
    expect(slash(e.view.state)?.query).toBe('tab');
    e.press('Enter');
    expect(slash(e.view.state)).toBeNull();
    expect(html(e)).toMatch(/^<p>Hi<\/p><table>/);
  });

  it('moves with the arrow keys and closes with Escape', () => {
    const e = open();
    e.type('/');
    e.press('ArrowDown');
    expect(slash(e.view.state)?.at).toBe(1);
    e.press('ArrowUp');
    e.press('ArrowUp');
    expect(slash(e.view.state)?.at).toBe(blocks.length - 1);
    e.press('Escape');
    expect(slash(e.view.state)).toBeNull();
    e.type('x');
    expect(html(e)).toBe('<p>/x</p>');
  });

  it('stays away from addresses, fractions and code', () => {
    for (const text of ['and/or', '1/2', 'a.test/b']) {
      const e = open();
      e.type(text);
      expect(slash(e.view.state), text).toBeNull();
    }
    const e = editor('<pre><code></code></pre>', { blocks: () => blocks });
    e.type('/');
    expect(slash(e.view.state)).toBeNull();
  });

  it('asks the library for a film, a recording or a file', () => {
    const library = vi.fn();
    const all = blocksFor({ upload: null, library, pictures: null, embed, button: () => {} });
    const e = editor('', { blocks: () => all });
    for (const word of ['video', 'podcast', 'pdf']) {
      e.type(`/${word}`);
      e.press('Enter');
    }
    expect(library.mock.calls).toEqual([['video'], ['audio'], ['document']]);
    expect(search(all, 'youtube')[0].id).toBe('embed');
    expect(html(e)).toBe('');
  });

  it('finds blocks by other words for them', () => {
    expect(search(blocks, 'todo')[0].id).toBe('tasks');
    expect(search(blocks, 'video')[0].id).toBe('embed');
    expect(search(blocks, 'h2')[0].id).toBe('h2');
    expect(search(blocks, 'zzz')).toEqual([]);
  });
});

describe('finding', () => {
  it('passes over case, accents and formatting', () => {
    const doc = parse('<p>Caf\u00e9 and c<strong>af</strong>e, cafe\u0301</p><ul><li>CAFE</li></ul><p>\u{1F389} cafe</p>');
    const hits = matches(doc, 'cafe');
    expect(hits.map(({ from, to }) => doc.textBetween(from, to))).toEqual(['Caf\u00e9', 'cafe', 'cafe\u0301', 'CAFE', 'cafe']);
    expect(matches(doc, '\u{1F389}').map(({ from, to }) => doc.textBetween(from, to))).toEqual(['\u{1F389}']);
    expect(matches(doc, ' ')).toEqual([]);
  });

  it('steps around and leaves the last match selected', () => {
    const e = editor('<p>one two one</p><p>one</p>');
    find(e.view, 'one');
    step(e.view, -1);
    expect(found(e.view.state).at).toBe(2);
    step(e.view, 1);
    step(e.view, 1);
    stopFinding(e.view);
    const { from, to } = e.view.state.selection;
    expect([from, to]).toEqual([9, 12]);
    expect(html(e)).toBe('<p>one two one</p><p>one</p>');
  });
});

it('counts words and minutes', () => {
  expect(countWords('It\u2019s a well-known \u2014 fact.')).toBe(4);
  expect(countWords('  ')).toBe(0);
  expect(countWords('\u4eca\u65e5\u306f\u6674\u308c\u3067\u3059')).toBeGreaterThan(2);
  expect(wordsIn(parse('<h2>One two</h2><p>a<br>b</p><table><tr><td>c</td><td>d</td></tr></table>'))).toBe(6);
  expect([minutesToRead(1), minutesToRead(228), minutesToRead(229)]).toEqual([1, 1, 2]);
});

describe('uploading', () => {
  const picture: Picture = { src: src('c'), alt: '', width: 800, height: 600 };
  const file = new File(['x'], 'boat.jpg', { type: 'image/jpeg' });
  function start() {
    const answers: { resolve: (p: Picture) => void; reject: (e: Error) => void }[] = [];
    const uploads = new Uploads(() => new Promise((resolve, reject) => void answers.push({ resolve, reject })), () => {});
    const e = editor('', { uploads });
    return { ...e, uploads, answers };
  }

  it('holds the place, saves only the finished picture, and is one step to undo', async () => {
    const e = start();
    e.paste({}, [file]);
    expect(html(e)).toBe('');
    expect(e.uploads.busy(e.view.state)).toBe(1);
    expect(e.view.dom.textContent).toContain('Uploading boat.jpg');
    e.answers[0].resolve(picture);
    await vi.waitFor(() => expect(e.uploads.busy(e.view.state)).toBe(0));
    const saved = `<figure><img src="${picture.src}" alt="" width="800" height="600"></figure>`;
    expect(html(e)).toBe(saved);
    e.press('z', MOD);
    expect(html(e)).toBe('');
    e.press('z', { ...MOD, shiftKey: true });
    expect(html(e)).toBe(saved);
  });

  it('finishes a picture that came back by redo', async () => {
    const e = start();
    e.paste({}, [file]);
    e.press('z', MOD);
    e.answers[0].resolve(picture);
    await Promise.resolve();
    e.press('z', { ...MOD, shiftKey: true });
    await vi.waitFor(() => expect(html(e)).toContain(picture.src));
  });

  it('says what went wrong and tries again', async () => {
    const e = start();
    e.paste({}, [file]);
    e.answers[0].reject(new Error('That file is too large.'));
    await vi.waitFor(() => expect(e.view.dom.textContent).toContain('That file is too large.'));
    expect(html(e)).toBe('');
    const again = [...e.view.dom.querySelectorAll('button')].find((b) => b.textContent === 'Try again');
    again?.click();
    e.answers[1].resolve(picture);
    await vi.waitFor(() => expect(html(e)).toContain(picture.src));
  });

  it('does not trust an address that is not from the library', async () => {
    const e = start();
    e.paste({}, [file]);
    e.answers[0].resolve({ ...picture, src: 'https://x.test/a.jpg' });
    await vi.waitFor(() => expect(e.view.dom.textContent).toContain('was not uploaded'));
    expect(html(e)).toBe('');
  });
});

describe('the clipboard', () => {
  it('links the selected words to a pasted address', () => {
    const e = editor('<p>read the guide</p>');
    e.select('guide', 'guide');
    e.paste({ 'text/plain': 'https://a.test/guide' });
    expect(html(e)).toBe('<p>read the <a href="https://a.test/guide">guide</a></p>');
  });

  it('makes an embed of a video address in an empty line, and a link elsewhere', () => {
    const video = 'https://youtu.be/dQw4w9WgXcQ';
    const e = editor();
    e.paste({ 'text/plain': video });
    expect(html(e)).toBe(`<figure data-embed="${video}"></figure>`);
    const other = editor('<p>see </p>');
    other.type('Watch ');
    other.paste({ 'text/plain': video });
    expect(html(other)).toContain(`<a href="${video}">${video}</a>`);
  });

  it('reads Markdown, unless Shift asks for plain text', async () => {
    vi.stubGlobal('ClipboardEvent', class {});
    const text = '# Title\n\n- a\n- [x] **b**\n\n==c==';
    const e = editor();
    e.paste({ 'text/plain': text });
    await vi.waitFor(() => expect(html(e)).toBe('<h2>Title</h2><ul><li>a</li><li data-checked="true"><strong>b</strong></li></ul><p><mark>c</mark></p>'));
    const plain = editor();
    plain.press('V', { ...MOD, shiftKey: true });
    plain.paste({ 'text/plain': '# Title' });
    expect(html(plain)).toBe('<p># Title</p>');
    vi.unstubAllGlobals();
  });

  it('keeps code from an editor as code', () => {
    const e = editor();
    e.paste({ 'text/html': '<div style="color:red"><span>a</span></div>', 'text/plain': 'if a:\n  b\n', 'vscode-editor-data': '{"mode":"python"}' });
    expect(html(e)).toBe('<pre><code class="language-python">if a:\n  b</code></pre>');
  });

  it('adds every kind of file, each in its own form', async () => {
    const at = (ext: string) => `/media/${'ab'.repeat(32)}.${ext}`;
    const send = async (file: File) => ({ src: at(file.name.split('.').pop()!), alt: '', name: file.name, width: /webm/.test(file.name) ? 640 : 0, height: /webm/.test(file.name) ? 360 : 0 });
    const uploads = new Uploads(send, () => {});
    const e = editor('', { uploads });
    const files = [
      new File(['x'], 'Kitchen tour.webm', { type: 'video/webm' }),
      new File(['x'], 'Interview.mp3', { type: 'audio/mpeg' }),
      new File(['x'], 'Price list.pdf', { type: 'application/pdf' }),
      new File(['x'], 'boat.png', { type: 'image/png' }),
    ];
    // The Finder puts the names on the clipboard as well.
    e.paste({ 'text/plain': files.map((f) => f.name).join('\r') }, files);
    expect(e.view.dom.textContent).toContain('Uploading Price list.pdf');
    expect(html(e)).toBe('');
    await vi.waitFor(() => expect(uploads.busy(e.view.state)).toBe(0));
    const saved =
      `<figure><video src="${at('webm')}" aria-label="Kitchen tour" width="640" height="360"></video></figure>` +
      `<figure><audio src="${at('mp3')}" aria-label="Interview"></audio></figure>` +
      `<figure><a href="${at('pdf')}">Price list</a></figure><figure><img src="${at('png')}" alt=""></figure>`;
    expect(html(e)).toBe(saved);
    // They play and look as on the published page, and stay what they are when they are read again.
    expect(e.view.dom.querySelector('video')?.controls).toBe(true);
    expect(e.view.dom.querySelector('.gesso-file')?.textContent).toBe('Price list PDF');
    expect(html(editor(saved))).toBe(saved);
  });

  it('pastes the words when a file is only a picture of them, and says what a refused file was', async () => {
    const uploads = new Uploads(() => Promise.reject(new Error('The library does not take files of this type.')), () => {});
    const e = editor('', { uploads });
    e.paste({ 'text/plain': 'Two cells' }, [new File(['x'], 'image.png', { type: 'image/png' })]);
    expect(html(e)).toBe('<p>Two cells</p>');
    e.paste({}, [new File(['x'], 'setup.exe')]);
    await vi.waitFor(() => expect(e.view.dom.textContent).toContain('setup.exe was not uploaded'));
    expect(e.view.dom.textContent).toContain('The library does not take files of this type.');
    expect(html(e)).toBe('<p>Two cells</p>');
  });

  it('refuses files it has no place for', () => {
    const tell = vi.fn();
    const none = editor('', { tell });
    none.paste({}, [new File(['x'], 'a.png', { type: 'image/png' })]);
    expect(tell).toHaveBeenLastCalledWith('Files cannot be added here.');
    expect(html(none)).toBe('');
  });
});
