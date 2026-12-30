// @vitest-environment jsdom
import { render } from 'preact';
import { useState } from 'preact/hooks';
import { act } from 'preact/test-utils';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { NodeSelection, TextSelection } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { completeLink } from './allow';
import { RichText, type RichTextProps } from './RichText';

const host = document.createElement('div');
document.body.append(host);

beforeAll(() => {
  // Not in the test document.
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.open = true;
  };
  HTMLElement.prototype.showPopover ??= function (this: HTMLElement) {
    this.removeAttribute('popover');
  };
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
});
afterEach(() => act(() => render(null, host)));

const show = (props: Partial<RichTextProps> = {}) => {
  const onChange = vi.fn();
  void act(() => render(<RichText label="Body" value="" onChange={onChange} {...props} />, host));
  return onChange;
};
const text = () => host.querySelector<HTMLElement>('[role=textbox]')!;
const button = (name: string) => [...host.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name)!;
const click = (name: string) => act(() => button(name).click());

describe('RichText', () => {
  it('is a named text box that says what is asked of it', () => {
    show({ required: true, invalid: true, describedBy: 'why', value: '<p>Hello there</p>' });
    const box = text();
    expect(box.getAttribute('aria-label')).toBe('Body');
    expect(box.getAttribute('aria-multiline')).toBe('true');
    expect(box.getAttribute('tabindex')).toBe('0');
    expect(box.getAttribute('aria-required')).toBe('true');
    expect(box.getAttribute('aria-invalid')).toBe('true');
    expect(box.getAttribute('aria-describedby')).toBe('why');
    expect(box.isContentEditable || box.getAttribute('contenteditable') === 'true').toBe(true);
    expect(host.textContent).toContain('2 words · 1 min read');
  });

  it('does not report a change for showing what is stored, however it is written', () => {
    const onChange = show({ value: '<DIV>Old <b>text</b><script>x()</script></DIV>' });
    expect(text().textContent).toBe('Old text');
    expect(onChange).not.toHaveBeenCalled();
    show({ value: '<p>Other</p>' });
    expect(text().textContent).toBe('Other');
  });

  it('looks at the tools of all texts before it changes those of one', async () => {
    const log: string[] = [];
    const did = (what: string) => log.at(-1) !== what && log.push(what);
    const styles = getComputedStyle;
    vi.stubGlobal('getComputedStyle', (el: Element) => (did('look'), styles(el)));
    const own = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'tabIndex')!;
    vi.spyOn(HTMLElement.prototype, 'tabIndex', 'set').mockImplementation(function (this: HTMLElement, value: number) {
      did('change');
      own.set!.call(this, value);
    });
    vi.spyOn(Element.prototype, 'scrollWidth', 'get').mockImplementation(() => (did('look'), 0));
    // A browser lets everything run that waits, between one of these and the next.
    const watchers: { tell: (entries: unknown[]) => void; seen: Element[] }[] = [];
    vi.stubGlobal('ResizeObserver', class {
      seen: Element[] = [];
      constructor(tell: (entries: unknown[]) => void) {
        watchers.push({ tell, seen: this.seen });
      }
      observe(el: Element) {
        this.seen.push(el);
      }
      unobserve() {}
      disconnect() {}
    });
    try {
      for (const many of [2, 9]) {
        log.length = 0;
        await act(async () => render(<>{Array.from({ length: many }, (_, n) => <RichText key={n} label={`${n}`} value="<p>a</p>" onChange={() => {}} />)}</>, host));
        await vi.waitFor(() => expect(host.querySelectorAll('[role=toolbar] [tabindex="0"]')).toHaveLength(many));
        // As often for nine as for two.
        expect(log).toEqual(['look', 'change']);
        log.length = 0;
        await act(async () => {
          for (const { tell, seen } of watchers.splice(0)) {
            tell(seen.map((target) => ({ target, contentRect: { width: 900 } })));
            await new Promise((done) => setTimeout(done));
          }
        });
        expect(log).toEqual(['look', 'change']);
        void act(() => render(null, host));
      }
    } finally {
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });

  it('puts the tools that have no room behind the three dots', async () => {
    let room = 0;
    let measured = () => {};
    vi.stubGlobal('ResizeObserver', class {
      constructor(tell: (entries: unknown[]) => void) {
        measured = () => tell([{ target: host.querySelector('[role=toolbar]'), contentRect: { width: room } }]);
      }
      observe() {}
      unobserve() {}
    });
    vi.spyOn(Element.prototype, 'clientWidth', 'get').mockImplementation(() => room);
    vi.spyOn(Element.prototype, 'scrollWidth', 'get').mockImplementation(function (this: Element) {
      return this.querySelectorAll('.rt-tool').length * 32;
    });
    const resize = async (width: number) => {
      room = width;
      await act(async () => measured());
    };
    const row = () => [...host.querySelectorAll('[role=toolbar] > .rt-group > .rt-tool')].map((tool) => tool.getAttribute('aria-label'));
    const list = () => {
      void click('More tools');
      const names = [...host.querySelectorAll('[role=menu] button > span')].map((name) => name.textContent);
      void click('More tools');
      return names;
    };
    try {
      room = 1000;
      show({ value: '<p>a</p>' });
      const wide = row();
      expect(wide).toContain('Write in full screen');
      expect(list()).toEqual(['Superscript', 'Subscript', 'Clear formatting']);
      await resize(230);
      await vi.waitFor(() => expect(row()).toEqual(['Bold', 'Italic', 'Link', 'More tools', 'Bulleted list', 'Add a block']));
      // Nothing is lost, and each tool is there once.
      expect([...row(), ...list()].sort()).toEqual([...wide, 'Superscript', 'Subscript', 'Clear formatting'].sort());
      void click('More tools');
      void act(() => [...host.querySelectorAll<HTMLElement>('[role=menu] button')].find((one) => one.textContent!.startsWith('Numbered list'))!.click());
      expect(text().querySelector('ol')).not.toBeNull();
      await resize(1000);
      expect(row()).toEqual(wide);
    } finally {
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });

  it('writes, and keeps its undo history when its own value comes back', () => {
    const values: string[] = [];
    function Page() {
      const [value, setValue] = useState('<p>a</p>');
      return <RichText label="Body" value={value} onChange={(html) => {
        values.push(html);
        setValue(html);
      }} />;
    }
    void act(() => render(<Page />, host));
    void click('Bulleted list');
    void click('Undo');
    expect(values).toEqual(['<ul><li>a</li></ul>', '<p>a</p>']);
    void click('Redo');
    expect(values.at(-1)).toBe('<ul><li>a</li></ul>');
    expect(button('Bulleted list').getAttribute('aria-pressed')).toBe('true');
  });

  it('takes a value from outside without reporting it or putting it in the undo history', () => {
    const onChange = show({ value: '<p>one</p>' });
    void act(() => render(<RichText label="Body" value="<p>one</p><p>two</p>" onChange={onChange} />, host));
    expect(text().textContent).toBe('onetwo');
    expect(onChange).not.toHaveBeenCalled();
    expect(button('Undo').disabled).toBe(true);
  });

  it('has no tools when it can only be read', () => {
    show({ readOnly: true, value: '<ul><li data-checked="true">a</li></ul>' });
    expect(text().getAttribute('contenteditable')).toBe('false');
    expect(text().getAttribute('aria-readonly')).toBe('true');
    expect(text().tabIndex).toBe(0);
    expect(host.querySelector('[role=toolbar]')).toBeNull();
    expect(host.querySelector<HTMLInputElement>('input[type=checkbox]')?.disabled).toBe(true);
  });

  it('has one tab stop in its tools and moves along them with the arrow keys', async () => {
    show({ value: '<p>a</p>' });
    const bar = host.querySelector<HTMLElement>('[role=toolbar]')!;
    const stops = () => [...bar.querySelectorAll<HTMLElement>('button')].filter((b) => b.tabIndex === 0 && !(b as HTMLButtonElement).disabled);
    await vi.waitFor(() => expect(stops()).toHaveLength(1));
    const press = (key: string) => act(() => void document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })));
    void act(() => stops()[0].focus());
    void press('ArrowRight');
    expect(document.activeElement).toBe(button('Bold'));
    expect(stops()).toEqual([button('Bold')]);
    void press('End');
    expect(document.activeElement).toBe(button('Write in full screen'));
    void press('Home');
    void press('ArrowDown');
    expect(document.activeElement?.getAttribute('role')).toBe('menuitemradio');
    expect(document.activeElement?.getAttribute('aria-checked')).toBe('true');
    void press('ArrowDown');
    void act(() => (document.activeElement as HTMLElement).click());
    expect(text().innerHTML).toBe('<h2>a</h2>');
  });

  it('keeps its shortcuts from the page around it', () => {
    const outside = vi.fn();
    document.addEventListener('keydown', outside);
    show({ value: '<p>a</p>' });
    void act(() => void text().dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, metaKey: true, bubbles: true, cancelable: true })));
    void act(() => void button('Bold').dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true })));
    expect(outside).not.toHaveBeenCalled();
    document.removeEventListener('keydown', outside);
  });

  it('fills the window and comes back with the same text and history', () => {
    const onChange = show({ value: '<p>a</p>' });
    void click('Bulleted list');
    void click('Write in full screen');
    const dialog = host.querySelector('dialog')!;
    expect(dialog.open).toBe(true);
    expect(dialog.contains(text())).toBe(true);
    const before = dialog.dataset.theme;
    void click(before === 'dark' ? 'Use light colors' : 'Use dark colors');
    expect(dialog.dataset.theme).not.toBe(before);
    void click('Done');
    expect(host.querySelector('dialog')).toBeNull();
    void click('Undo');
    expect(onChange).toHaveBeenLastCalledWith('<p>a</p>', expect.any(String));
  });

  it('puts an answer in the place of the selected words, or of everything, as one step', async () => {
    const asked: [string, boolean][] = [];
    let answer: { text: string; added?: boolean } | undefined = { text: '<p>big</p>' };
    let view!: EditorView;
    const onChange = show({ value: '<p>A very large cake</p>', onReady: (v) => (view = v), askAi: async (html, part) => {
      asked.push([html, part]);
      return answer;
    } });
    const choose = (from: number, to = from) => act(() => view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, from, to))));
    const ask = () => act(async () => {
      button('Write with AI').click();
      // The tools follow with the next frame.
      await new Promise((done) => setTimeout(done, 40));
    });
    void choose(3, 13);
    await ask();
    expect(asked).toEqual([['<p>very large</p>', true]]);
    expect(onChange).toHaveBeenLastCalledWith('<p>A big cake</p>', expect.any(String));
    void click('Undo');
    expect(text().textContent).toBe('A very large cake');
    void choose(3);
    answer = { text: '<p>Cake</p><ul><li>one</li></ul>' };
    await ask();
    expect(asked[1]).toEqual(['<p>A very large cake</p>', false]);
    expect(text().textContent).toBe('Cakeone');
    void click('Undo');
    expect(text().textContent).toBe('A very large cake');
    answer = undefined;
    await ask();
    expect(text().textContent).toBe('A very large cake');
  });

  it('has tools for a film and for a file, also after a quick tap', async () => {
    const at = (n: string, ext: string) => `/media/${n.repeat(64)}.${ext}`;
    let view!: EditorView;
    const pickMedia = vi.fn(async () => ({ src: at('c', 'xlsx'), alt: '', name: 'Prices 2027.xlsx', width: 0, height: 0 }));
    const onChange = show({
      value: `<figure><video src="${at('a', 'mp4')}"></video></figure><figure><a href="${at('b', 'pdf')}">Prices</a><figcaption>All of them</figcaption></figure>`,
      onReady: (v) => (view = v),
      pickMedia,
    });
    const select = (n: number) => act(() => {
      const pos = n ? view.state.doc.child(0).nodeSize : 0;
      text().focus();
      const sheet = host.querySelector('.rt-sheet')!;
      // Up again before anything could be drawn.
      sheet.dispatchEvent(new Event('pointerdown', { bubbles: true }));
      sheet.dispatchEvent(new Event('pointerup', { bubbles: true }));
      view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)));
    });
    void select(0);
    expect(host.querySelector('[role=toolbar][aria-label=Video]')).not.toBeNull();
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
    void click('Play');
    expect(play).toHaveBeenCalled();
    void click('Name');
    const field = host.querySelector<HTMLInputElement>('form[aria-label=Name] input')!;
    field.value = 'Our kitchen';
    void act(() => void field.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })));
    expect(onChange.mock.lastCall?.[0]).toContain('aria-label="Our kitchen"');

    void select(1);
    expect(button('Play')).toBeUndefined();
    await act(async () => button('Replace').click());
    expect(pickMedia).toHaveBeenCalledWith('document');
    expect(onChange.mock.lastCall?.[0]).toContain(`<figure><a href="${at('c', 'xlsx')}">Prices 2027</a><figcaption>All of them</figcaption></figure>`);
  });

  it('counts pictures that are still going up, and reports them when they are there', async () => {
    const onUploading = vi.fn();
    let done = (_: { src: string; alt: string; width: number; height: number }) => {};
    const onChange = show({ onUploading, onUpload: () => new Promise((resolve) => (done = resolve)) });
    const input = host.querySelector<HTMLInputElement>('input[type=file]')!;
    Object.defineProperty(input, 'files', { value: [new File(['x'], 'a.png', { type: 'image/png' })] });
    void act(() => void input.dispatchEvent(new Event('change', { bubbles: true })));
    expect(onUploading).toHaveBeenLastCalledWith(1);
    expect(host.textContent).toContain('Uploading a file');
    await act(async () => done({ src: `/media/${'a'.repeat(64)}.png`, alt: '', width: 1, height: 1 }));
    await vi.waitFor(() => expect(onUploading).toHaveBeenLastCalledWith(0));
    // The finished picture is part of the value without another keystroke.
    expect(onChange).toHaveBeenLastCalledWith(`<figure><img src="/media/${'a'.repeat(64)}.png" alt="" width="1" height="1"></figure>`, expect.any(String));
  });
});

it('completes the address of a link', () => {
  expect(completeLink(' example.com ')).toBe('https://example.com');
  expect(completeLink('example.com/a?b=1#c')).toBe('https://example.com/a?b=1#c');
  expect(completeLink('ann@example.com')).toBe('mailto:ann@example.com');
  expect(completeLink('/about')).toBe('/about');
  expect(completeLink('#top')).toBe('#top');
  expect(completeLink('tel:+123')).toBe('tel:+123');
  expect(completeLink('javascript:x()')).toBeNull();
  expect(completeLink('two words')).toBeNull();
  expect(completeLink('')).toBeNull();
  expect(completeLink('docs/setup')).toBe('/docs/setup');
  expect(completeLink('../about/')).toBe('/about/');
  expect(completeLink('пример.рф')).toBe('https://пример.рф');
  expect(completeLink('shop.xn--p1ai:8080/a')).toBe('https://shop.xn--p1ai:8080/a');
  expect(completeLink('v1.2/notes')).toBe('/v1.2/notes');
  for (const words of ['hello', 'price-list.pdf', 'about.html', 'v1', '?page=2', '1.5', 'v1.2', '2.0.1', '1.2.3-beta1', 'e.g']) expect(completeLink(words), words).toBeNull();
});

it('looks for a page when words are typed instead of an address', async () => {
  const pickLink = vi.fn(async () => null as { href: string; label: string } | null);
  const onChange = show({ value: '<p>Read</p>', pickLink });
  const type = (value: string) => act(() => {
    const input = host.querySelector<HTMLInputElement>('.rt-form input')!;
    input.value = value;
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  const send = () => act(async () => void host.querySelector('.rt-form form')!.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true })));
  await click('Link');
  type(' hello ');
  expect(button('Search this site')).toBeTruthy();
  await send();
  expect(pickLink).toHaveBeenCalledWith('hello');
  expect(onChange, 'nothing was chosen').not.toHaveBeenCalled();
  type('javascript:x()');
  await send();
  expect(host.querySelector('.rt-form [role=alert]')!.textContent).toContain('Use a web address');
  expect(pickLink).toHaveBeenCalledTimes(1);
  pickLink.mockResolvedValueOnce({ href: '/hello', label: 'Hello' });
  type('hello');
  await send();
  expect(onChange.mock.lastCall![0]).toContain('<a href="/hello">Hello</a>');
});

describe('others in the same text', () => {
  it('takes in what others wrote around the cursor, and says what it showed before the next letter', () => {
    let view!: EditorView;
    const onReady = (ready: EditorView) => void (view = ready);
    const value = '<p>One</p><p>Two</p><p>Three</p><p>Four</p>';
    show({ value, onReady });
    // After "Tw" in the second paragraph.
    void act(() => view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 8))));
    const theirs = '<p>New</p><p>One by Ana</p><p>Two</p><p>Four</p><p>Five</p>';
    const onChange = show({ value: theirs, onReady });
    expect(text().textContent).toBe('NewOne by AnaTwoFourFive');
    expect(onChange).not.toHaveBeenCalled();
    expect(view.state.selection.$from.parent.textContent).toBe('Two');
    expect(view.state.selection.$from.parentOffset).toBe(2);
    void act(() => view.dispatch(view.state.tr.insertText('!')));
    expect(onChange).toHaveBeenLastCalledWith(theirs.replace('Two', 'Tw!o'), theirs);
  });

  it('keeps the space at the end of the line that somebody writes, which the server stores without it', () => {
    let view!: EditorView;
    const onReady = (ready: EditorView) => void (view = ready);
    show({ value: '<p>One</p><p>Two</p>', onReady });
    void act(() => view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 9)).insertText(' ')));
    // Saved, and then somebody else writes above it and below it.
    for (const value of ['<p>One</p><p>Two</p>', '<p>New</p><p>One</p><p>Two</p><p>Three</p>']) {
      const onChange = show({ value, onReady });
      expect(view.state.selection.$from.parent.textContent).toBe('Two ');
      expect(onChange).not.toHaveBeenCalled();
    }
    const onChange = show({ value: '<p>New</p><p>One</p><p>Two</p><p>Three</p>', onReady });
    void act(() => view.dispatch(view.state.tr.insertText('words')));
    expect(onChange).toHaveBeenLastCalledWith('<p>New</p><p>One</p><p>Two words</p><p>Three</p>', '<p>New</p><p>One</p><p>Two</p><p>Three</p>');
    // Where nobody writes, the text is as it is stored.
    void act(() => view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 2)).insertText(' ', 4, 4)));
    void act(() => view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 9))));
    show({ value: '<p>New</p><p>One more</p><p>Two words</p><p>Three</p>', onReady });
    expect(view.state.doc.child(0).textContent).toBe('New');
    expect(view.state.doc.child(1).textContent).toBe('One more');
  });

  it('marks the paragraph that somebody else writes in, and says where its own cursor goes', () => {
    const onPlace = vi.fn();
    let view!: EditorView;
    show({ value: '<p>One</p><p>Two</p>', writers: [{ name: 'Ana', paragraph: 1 }], onPlace, onReady: (ready) => void (view = ready) });
    expect([...text().children].map((block) => block.getAttribute('data-writer'))).toEqual([null, 'Ana']);
    void act(() => view.focus());
    void act(() => view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 7))));
    expect(onPlace).toHaveBeenLastCalledWith(1);
    show({ value: '<p>One</p><p>Two</p>', writers: [] });
    expect(host.querySelector('[data-writer]')).toBeNull();
  });
});
