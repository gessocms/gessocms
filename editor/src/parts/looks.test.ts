import { describe, expect, it } from 'vitest';
import { createStore, enableEditing } from '../state/edits';
import { createDoc, shownRoot } from '../state/store';
import type { Node, Page } from '../state/types';
import { lensOf, sharedOp, variantsOf, variantsPatch, withLook } from './looks';

const button: Node = { id: 'b', kind: 'button', props: { label: 'Call', look: 'main' }, style: { color: 'red', 'padding-top': '4px' }, children: [] };
const text: Node = { id: 't', kind: 'text', props: { text: 'Hi' }, children: [] };
const root: Node = { id: 'p', kind: 'page', props: { variants: [{ id: 'dark', name: 'Dark' }] }, children: [{ id: 's', kind: 'section', props: {}, children: [button, text] }] };
const page: Page = { id: 'part', name: 'Call', kind: 'part', root };

function open() {
  const store = enableEditing(createDoc());
  store.load(page);
  store.set({ lens: lensOf('dark') });
  const at = (id: string, from = store.getState().page!.root): Node => {
    const found = [from, ...from.children, ...from.children.flatMap((child) => child.children)].find((node) => node.id === id);
    return found!;
  };
  return { store, at, shown: (id: string) => at(id, shownRoot(store.getState())!) };
}

describe('a look of a shared part', () => {
  it('takes the design that is changed in it, and nothing else', () => {
    const { store, at, shown } = open();
    store.apply([{ op: 'set_style', id: 'b', prop: 'color', value: 'white' }]);
    expect(at('b').style).toEqual(button.style);
    expect(at('b').props).toMatchObject({ shared: { looks: { dark: { style: { color: 'white' } } } } });
    expect(shown('b').style).toMatchObject({ color: 'white', 'padding-top': '4px' });
    // Words are the same in every look.
    store.apply([{ op: 'set', id: 't', prop: 'text', value: 'Bye' }]);
    expect(at('t').props).toEqual({ text: 'Bye' });
    // Every step can be taken back.
    store.undo();
    store.undo();
    expect(store.getState().page!.root).toEqual(root);
  });

  it('takes away what the usual one has, and goes back to it when that is cleared', () => {
    const { store, at, shown } = open();
    store.apply([{ op: 'unset_style', id: 'b', prop: 'color' }]);
    expect(shown('b').style).toEqual({ 'padding-top': '4px' });
    store.apply([{ op: 'set_style', id: 'b', prop: 'color', value: 'white' }]);
    store.apply([{ op: 'unset_style', id: 'b', prop: 'color' }]);
    expect(shown('b').style).toEqual(button.style);
    // A shorter way to write four sides takes the place of one of them, also when the look had one of its own.
    store.apply([{ op: 'set_style', id: 'b', prop: 'padding-top', value: '9px' }]);
    store.apply([{ op: 'unset_style', id: 'b', prop: 'padding-top' }, { op: 'set_style', id: 'b', prop: 'padding', value: '2px' }]);
    expect(shown('b').style).toEqual({ color: 'red', padding: '2px' });
    // The same as in the usual look says nothing.
    store.apply([{ op: 'set_style', id: 'b', prop: 'padding-top', value: '4px' }, { op: 'unset_style', id: 'b', prop: 'padding' }]);
    expect(at('b')).toEqual(button);
  });

  it('gives a button another style, and leaves out a block', () => {
    const { store, shown } = open();
    store.apply([{ op: 'unset', id: 'b', prop: 'look' }]);
    expect(shown('b').props).not.toHaveProperty('look');
    store.apply([sharedOp('t', withLook(undefined, 'dark', { hidden: true }))]);
    expect(shown('s').children.map(({ id }) => id)).toEqual(['b']);
    store.set({ lens: null });
    expect(shown('s').children).toHaveLength(2);
  });

  it('wears block styles, dark colors and states of its own', () => {
    const { store, at, shown } = open();
    store.apply([{ op: 'set', id: 'b', prop: 'classes', value: 'card' }, { op: 'set_style', id: 'b', prop: 'dark:hover:color', value: 'white' }]);
    expect(at('b')).toMatchObject({ props: { label: 'Call', look: 'main', shared: { looks: { dark: { classes: 'card', style: { 'dark:hover:color': 'white' } } } } }, style: button.style });
    expect(at('b').props).not.toHaveProperty('classes');
    expect(shown('b').props).toMatchObject({ classes: 'card' });
  });

  it('draws what is the same in it only once', () => {
    const lens = lensOf('dark');
    expect(lens.show(root)).toBe(root);
    expect(createStore().getState().lens).toBeUndefined();
  });

  it('takes what blocks say about it along when it goes', () => {
    const { store, at } = open();
    store.apply([{ op: 'set_style', id: 'b', prop: 'color', value: 'white' }, { op: 'set', id: 's', prop: 'shared', value: { name: 'Box' } }]);
    store.apply(variantsPatch(store.getState().page!.root, []));
    expect(variantsOf(store.getState().page!.root)).toEqual([]);
    expect(at('b')).toEqual(button);
    expect(at('s').props).toEqual({ shared: { name: 'Box' } });
    store.undo();
    expect(variantsOf(store.getState().page!.root)).toEqual([{ id: 'dark', name: 'Dark' }]);
    expect(at('b').props).toHaveProperty('shared');
  });
});
