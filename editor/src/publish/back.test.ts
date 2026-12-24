import { describe, expect, it } from 'vitest';
import { fixturePage } from '../api/fixtures';
import type { GessoHost } from '../state';
import { enableEditing } from '../state/edits';
import { createDoc } from '../state/store';
import { tellReplaced } from './back';
import type { Subject } from './subject';
import { showing, tell } from './went';

const subject = { kind: 'page', id: fixturePage.id } as Subject;
const said = { title: 'The older version is your draft', line: '' };

function restored(undoable = true) {
  const store = enableEditing(createDoc());
  const page = structuredClone(fixturePage);
  store.load(page);
  const type = (value: string) => store.apply([{ op: 'set', id: 'hero-title', prop: 'text', value }]);
  type('My words');
  // Only the name was another one, so no block changed.
  if (undoable) store.replace({ ...store.getState().page!, name: 'Contact' }, 'c1');
  tellReplaced({ store } as unknown as GessoHost, subject, said, undoable);
  return { store, type };
}

describe('the card about a draft that was replaced', () => {
  it('goes with the next edit and with an undo from elsewhere, so its Undo is never about another step', () => {
    const { store } = restored();
    const { undo } = showing()!;
    store.undo();
    expect(showing()).toBeUndefined();
    store.redo();
    expect(undo).toBeTypeOf('function');
    const next = restored();
    next.store.select('hero');
    expect(showing()?.said).toBe(said);
    next.type('More');
    expect(showing()).toBeUndefined();
  });

  it('offers no Undo without a step of its own', () => {
    const { type } = restored(false);
    expect(showing()).toMatchObject({ said, undo: undefined });
    type('More');
    expect(showing()).toBeUndefined();
  });

  it('leaves the card alone that came after it', () => {
    const { type } = restored();
    const online = { what: 'online', subject } as const;
    tell(online);
    type('More');
    expect(showing()).toBe(online);
  });
});
