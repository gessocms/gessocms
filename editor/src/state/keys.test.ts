import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { handleDocKey, handleDocZ } from './keys';

class FakeEl {
  tagName = 'DIV';
  isContentEditable = false;
  closest() {
    return null;
  }
}

function event(init: {
  key: string;
  ctrlKey?: boolean;
  metaKey?: boolean;
  shiftKey?: boolean;
  tag?: string;
  contentEditable?: boolean;
}): KeyboardEvent {
  const el = new FakeEl();
  el.tagName = init.tag ?? 'DIV';
  el.isContentEditable = init.contentEditable ?? false;
  return {
    key: init.key,
    ctrlKey: init.ctrlKey ?? true,
    metaKey: init.metaKey ?? false,
    shiftKey: init.shiftKey ?? false,
    target: el,
    preventDefault: vi.fn(),
  } as unknown as KeyboardEvent;
}

describe('handleDocKey', () => {
  beforeEach(() => vi.stubGlobal('HTMLElement', FakeEl));
  afterEach(() => vi.unstubAllGlobals());

  it('redoes on Ctrl+Y and Ctrl+Shift+Z, undoes on Ctrl+Z', () => {
    const actions = { undo: vi.fn(), redo: vi.fn() };
    expect(handleDocKey(event({ key: 'y' }), actions)).toBe(true);
    expect(actions.redo).toHaveBeenCalledTimes(1);
    expect(handleDocKey(event({ key: 'z', shiftKey: true }), actions)).toBe(true);
    expect(actions.redo).toHaveBeenCalledTimes(2);
    expect(handleDocKey(event({ key: 'z' }), actions)).toBe(true);
    expect(actions.undo).toHaveBeenCalledTimes(1);
  });

  it('Ctrl+Z undoes and Ctrl+Shift+Z redos without the lazy edit module', () => {
    const actions = { undo: vi.fn(), redo: vi.fn() };
    expect(handleDocZ(event({ key: 'z' }), actions)).toBe(true);
    expect(actions.undo).toHaveBeenCalledTimes(1);
    expect(handleDocZ(event({ key: 'z', shiftKey: true }), actions)).toBe(true);
    expect(actions.redo).toHaveBeenCalledTimes(1);
  });

  it('leaves inputs and contenteditable to the browser', () => {
    const actions = { undo: vi.fn(), redo: vi.fn() };
    expect(handleDocKey(event({ key: 'y', tag: 'INPUT' }), actions)).toBe(false);
    expect(handleDocKey(event({ key: 'z', contentEditable: true }), actions)).toBe(false);
    expect(actions.undo).not.toHaveBeenCalled();
    expect(actions.redo).not.toHaveBeenCalled();
  });

  it('Ctrl+Z inside a text input does not undo the page', () => {
    const actions = { undo: vi.fn(), redo: vi.fn() };
    expect(handleDocZ(event({ key: 'z', tag: 'INPUT' }), actions)).toBe(false);
    expect(actions.undo).not.toHaveBeenCalled();
    expect(actions.redo).not.toHaveBeenCalled();
  });
});
