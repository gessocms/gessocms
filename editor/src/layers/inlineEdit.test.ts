// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import type { Node } from '../state/types';
import { textEditPatch } from './inlineEdit';

const heading = (text: string, rich?: boolean): Node => ({
  id: 'h1',
  kind: 'heading',
  props: rich ? { text, level: 1, rich: true } : { text, level: 1 },
  children: [],
});

const text = (value: string, rich?: boolean): Node => ({
  id: 't1',
  kind: 'text',
  props: rich ? { text: value, rich: true } : { text: value },
  children: [],
});

describe('textEditPatch', () => {
  it('keeps what is written in every block that has words on the page', () => {
    for (const [kind, prop] of [['heading', 'text'], ['text', 'text'], ['link', 'text'], ['accordion', 'text'], ['button', 'label']]) {
      const node = { id: 'n', kind, props: { [prop!]: 'Old' }, children: [] } as unknown as Node;
      expect(textEditPatch(node, 'New')).toEqual([{ op: 'set', id: 'n', prop, value: 'New' }]);
    }
  });
  it('sets sanitized markup and marks heading/text as rich', () => {
    expect(textEditPatch(heading('Hello'), '<b>Hello</b>')).toEqual([
      { op: 'set', id: 'h1', prop: 'text', value: '<b>Hello</b>' },
      { op: 'set', id: 'h1', prop: 'rich', value: true },
    ]);
    expect(textEditPatch(text('Hi'), '<i>Hi</i>')).toEqual([
      { op: 'set', id: 't1', prop: 'text', value: '<i>Hi</i>' },
      { op: 'set', id: 't1', prop: 'rich', value: true },
    ]);
  });

  it('strips unsafe HTML and javascript hrefs before applying', () => {
    expect(textEditPatch(heading('x'), '<b onclick="alert(1)">ok</b><script>alert(1)</script>')).toEqual([
      { op: 'set', id: 'h1', prop: 'text', value: '<b>ok</b>' },
      { op: 'set', id: 'h1', prop: 'rich', value: true },
    ]);
    expect(textEditPatch(heading('x'), '<a href="javascript:alert(1)">x</a>')).toEqual([
      { op: 'set', id: 'h1', prop: 'text', value: '<a>x</a>' },
      { op: 'set', id: 'h1', prop: 'rich', value: true },
    ]);
  });

  it('unsets rich when markup is removed', () => {
    expect(textEditPatch(heading('<b>Hi</b>', true), 'Hi')).toEqual([
      { op: 'set', id: 'h1', prop: 'text', value: 'Hi' },
      { op: 'unset', id: 'h1', prop: 'rich' },
    ]);
  });

  it('edits link and button as plaintext', () => {
    const link: Node = { id: 'l1', kind: 'link', props: { text: 'Home', href: '/' }, children: [] };
    expect(textEditPatch(link, '<b>Home</b>')).toEqual([{ op: 'set', id: 'l1', prop: 'text', value: '<b>Home</b>' }]);
    const button: Node = { id: 'b1', kind: 'button', props: { label: 'Go', href: '/' }, children: [] };
    expect(textEditPatch(button, 'Stay')).toEqual([{ op: 'set', id: 'b1', prop: 'label', value: 'Stay' }]);
  });

  it('keeps characters that HTML writes another way', () => {
    // What the canvas reads back from the page after someone types these.
    expect(textEditPatch(heading('x'), 'Salt &amp; &lt;Pepper&gt;&nbsp;')).toEqual([
      { op: 'set', id: 'h1', prop: 'text', value: 'Salt & <Pepper> ' },
    ]);
    expect(textEditPatch(heading('x'), 'Type &amp;lt; here')).toEqual([
      { op: 'set', id: 'h1', prop: 'text', value: 'Type &lt; here' },
    ]);
    expect(textEditPatch(heading('Salt & Pepper'), 'Salt &amp; Pepper')).toBeNull();
    expect(textEditPatch(text('x'), '10&nbsp;km &amp; <b>more</b>')).toEqual([
      { op: 'set', id: 't1', prop: 'text', value: '10\u00a0km &amp; <b>more</b>' },
      { op: 'set', id: 't1', prop: 'rich', value: true },
    ]);
  });

  it('returns null when nothing changed', () => {
    expect(textEditPatch(heading('Hello'), 'Hello')).toBeNull();
    expect(textEditPatch(heading('<b>Hi</b>', true), '<b>Hi</b>')).toBeNull();
  });
});
