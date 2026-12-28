// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { useState } from 'preact/hooks';
import { expect, it, vi } from 'vitest';
import type { RichTextFieldProps } from '../richtext/RichTextField';
import type { SubField, Value } from './model';

let shown: RichTextFieldProps;
vi.mock('../richtext/Lazy', () => ({ RichTextField: (props: RichTextFieldProps) => ((shown = props), null) }));
const { FieldControl } = await import('./FieldControl');

it('lets the link for a call follow its number in the text of a post, and leaves the text alone while somebody writes', () => {
  const link = (href: string, words: string) => `<p>Call <a href="${href}">${words}</a> or <a href="/contact">write</a>.</p>`;
  let stored: Value | undefined;
  let set!: (value: Value | undefined) => void;
  function Post() {
    [stored, set] = useState<Value | undefined>(link('tel:05550100', '0555 0100'));
    return <FieldControl field={{ key: 'body', name: 'Text', type: 'richtext' } as SubField} path="body" value={stored} onChange={set}
      form={{ problem: () => undefined, readOnly: false } as unknown as Parameters<typeof FieldControl>[0]['form']} />;
  }
  act(() => render(<Post />, document.createElement('div')));
  // The editor goes on sending the link it was given.
  for (const words of ['0555 01', '0', '0201', '0201 118']) {
    act(() => shown.onChange(link('tel:05550100', words), shown.value));
    expect(shown.value).toBe(link('tel:05550100', words));
  }
  expect(stored).toBe(link('tel:0201118', '0201 118'));
  // Words without a number lead where the text led when it was opened.
  act(() => shown.onChange(link('tel:05550100', 'Call us'), shown.value));
  expect(stored).toBe(link('tel:05550100', 'Call us'));
  // Another version of the post is shown as it is.
  act(() => set(link('mailto:hello@example.com', 'hello@example.com')));
  expect(shown.value).toBe(link('mailto:hello@example.com', 'hello@example.com'));
  act(() => shown.onChange(link('mailto:hello@example.com', 'rosa@casa.test'), shown.value));
  expect(stored).toBe(link('mailto:rosa@casa.test', 'rosa@casa.test'));
});

it('asks for a time of day with a clock, and shows one that was written in another way as it is', () => {
  const field = { key: 'opens', name: 'Opens', type: 'text', options: { pattern: '([01][0-9]|2[0-3]):[0-5][0-9]' } } as SubField;
  const seen: (Value | undefined)[] = [];
  const shownAs = (value?: string) => {
    const box = document.createElement('div');
    act(() => render(<FieldControl field={field} path="opens" value={value} onChange={(next) => seen.push(next)}
      form={{ problem: () => undefined, readOnly: false } as unknown as Parameters<typeof FieldControl>[0]['form']} />, box));
    return box;
  };
  const input = shownAs().querySelector('input')!;
  expect(input.type).toBe('time');
  input.value = '07:30';
  act(() => void input.dispatchEvent(new Event('input', { bubbles: true })));
  expect(seen).toEqual(['07:30']);
  act(() => shownAs('09:00').querySelector<HTMLButtonElement>('[aria-label="Clear the time"]')!.click());
  expect(seen).toEqual(['07:30', undefined]);
  expect(shownAs('9 am').querySelector('input')!.type).toBe('text');
});
