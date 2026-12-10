import { describe, expect, it } from 'vitest';
import type { Node } from '../state';
import { extraText, nodeLabel } from './label';

const node = (kind: string, props: Record<string, unknown>): Node =>
  ({ id: 'n', kind, props, children: [] }) as Node;

describe('extraText', () => {
  it('uses own text, label, or alt, trimmed', () => {
    expect(extraText(node('heading', { text: '  Hello  ' }))).toBe('Hello');
    expect(extraText(node('button', { label: 'Go' }))).toBe('Go');
    expect(extraText(node('image', { alt: 'Photo' }))).toBe('Photo');
  });

  it('cuts long copy to 80 characters', () => {
    const text = 'a'.repeat(120);
    expect(extraText(node('text', { text }))).toBe('a'.repeat(80));
  });

  it('ignores inherited props', () => {
    const props = Object.create({ text: 'inherited' }) as Record<string, unknown>;
    expect(extraText(node('heading', props))).toBe('');
  });
});

describe('nodeLabel', () => {
  it('joins kind and extra text', () => {
    expect(nodeLabel(node('heading', { text: 'Title' }))).toBe('heading · Title');
    expect(nodeLabel(node('section', {}))).toBe('section');
  });
});
