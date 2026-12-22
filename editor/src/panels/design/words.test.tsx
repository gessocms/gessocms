// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it } from 'vitest';
import { fixturePage } from '../../api/fixtures';
import { findNode, type Node } from '../../state';
import { createStore } from '../../state/edits';
import { ContentFields } from './ContentFields';

it('shows the words of a heading with formatting, and keeps the formatting until they are typed over', () => {
  const s = createStore();
  s.load(structuredClone(fixturePage));
  Object.assign(globalThis.__gesso!, { store: s, useDoc: (pick: (state: ReturnType<typeof s.getState>) => unknown) => pick(s.getState()) });
  const text = 'A <strong>calm</strong> room<br>&amp; view';
  s.apply([{ op: 'insert', parent: 'hero', index: 0, node: { id: 'title', kind: 'heading', props: { text, level: 2, rich: true }, children: [] } as Node }]);
  const heading = () => findNode(s.getState().page!.root, 'title')!;
  const box = document.body.appendChild(document.createElement('div'));
  void act(() => render(<ContentFields node={heading()} />, box));
  const field = box.querySelector('textarea')!;
  expect(field.value).toBe('A calm room\n& view');
  expect(box.textContent).toContain('This heading has formatting');
  void act(() => {
    field.value = 'A calm house';
    field.dispatchEvent(new Event('input', { bubbles: true }));
  });
  expect(heading().props).toMatchObject({ text: 'A calm house' });
  expect(heading().props).not.toHaveProperty('rich');
  s.undo();
  expect(heading().props).toMatchObject({ text, rich: true });
});
