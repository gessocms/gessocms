import { describe, expect, it } from 'vitest';
import { findNode, isCssValue, type Node } from '../../state';
import { applyPatch } from '../../state/patch';
import { styleOps } from './apply';
import { allSides, atDevice, isLinked, narrower, oneSide, overrides, styleAt, type Write } from './breakpoints';

const box = (style: Node['style'], props = {}): Node =>
  ({ id: 'box', kind: 'container', props, style, children: [] }) as Node;
const write = (node: Node, writes: Write[]): Node => {
  const root = { id: 'root', kind: 'page', props: {}, children: [node] } as Node;
  return findNode(applyPatch(root, styleOps(node, writes, isCssValue)), 'box')!;
};

describe('styles at a device', () => {
  it('inherits from wider screens and lets narrower ones override', () => {
    const node = box({ color: '#111111', 'font-size': '48px', 'tablet:font-size': '36px', 'mobile:color': '#222222' });
    expect(styleAt(node, atDevice('desktop'))).toEqual({ color: '#111111', 'font-size': '48px' });
    expect(styleAt(node, atDevice('tablet'))).toEqual({ color: '#111111', 'font-size': '36px' });
    expect(styleAt(node, atDevice('mobile'))).toEqual({ color: '#222222', 'font-size': '36px' });
    expect(overrides(node, 'mobile:')).toEqual(['mobile:color']);
    expect(overrides(node, '')).toEqual([]);
    expect(narrower(node, '', ['font-size'])).toEqual(['tablet']);
    expect(narrower(node, 'tablet:', ['color'])).toEqual(['mobile']);
  });

  it('lets a later shorthand set back the sides, as the published CSS does', () => {
    const node = box({ 'padding-top': '40px', 'tablet:padding': '8px', 'mobile:padding-left': '2px' });
    expect(styleAt(node, 'tablet:')).toEqual({ padding: '8px' });
    expect(styleAt(node, 'mobile:')).toEqual({ padding: '8px', 'padding-left': '2px' });
    expect(isLinked(node, 'tablet:', 'padding')).toBe(true);
    expect(isLinked(node, 'mobile:', 'padding')).toBe(false);
  });

  it('shows padding an older page keeps as a number', () => {
    expect(styleAt(box({}, { padding: 64 }), '')).toEqual({ padding: '64px' });
  });
});

describe('edits at a device', () => {
  it('writes and resets only that device', () => {
    const start = box({ 'font-size': '48px' });
    const small = write(start, [{ prop: 'mobile:font-size', value: '24px' }]);
    expect(small.style).toEqual({ 'font-size': '48px', 'mobile:font-size': '24px' });
    expect(write(small, [{ prop: 'mobile:font-size', value: '' }]).style).toEqual({ 'font-size': '48px' });
  });

  it('keeps the other three sides when one side of a shorthand changes', () => {
    const node = write(box({ padding: '64px 10%' }), oneSide(box({ padding: '64px 10%' }), '', 'padding', 'top', '8px'));
    expect(node.style).toEqual({ 'padding-top': '8px', 'padding-right': '10%', 'padding-bottom': '64px', 'padding-left': '10%' });
  });

  it('changes one side on a phone without copying the others', () => {
    const start = box({ padding: '64px' });
    const node = write(start, oneSide(start, 'mobile:', 'padding', 'top', '8px'));
    expect(node.style).toEqual({ padding: '64px', 'mobile:padding-top': '8px' });
    const all = write(node, allSides('mobile:', 'padding', '4px'));
    expect(all.style).toEqual({ padding: '64px', 'mobile:padding': '4px' });
  });

  it('replaces padding kept as a number', () => {
    const start = box({}, { padding: 64 });
    const node = write(start, oneSide(start, '', 'padding', 'left', '0px'));
    expect(node.props).toEqual({});
    expect(node.style).toEqual({ 'padding-top': '64px', 'padding-right': '64px', 'padding-bottom': '64px', 'padding-left': '0px' });
  });
});
