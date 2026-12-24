import { useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { can } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Menu } from '../ui/Menu';
import { useUnsaved } from '../ui/unsaved';
import { createView, deleteView, patchView, type ListQuery, type View } from './api';
import { CHECK, Icon, VIEWS } from './Icon';
import type { Collection } from './model';
import { announce } from '../ui/notice';
import { isNarrowed, viewQuery } from './table';

/** Searches and filters that somebody kept under a name. */
export function Views({ collection, views, reload, active, query, columns, open, close, mark }: {
  collection: Collection; views: View[]; reload: () => void; active: string; query: ListQuery; columns: string[];
  open: (view: View) => void; close: () => void; mark: (view: string) => void;
}) {
  const [naming, name] = useState<View | 'new'>();
  const view = views.find((v) => v.id === active);
  const now = viewQuery(query, columns);
  const changed = !!view && JSON.stringify(sorted(now)) !== JSON.stringify(sorted({ ...view.query, columns: view.query.columns ?? columns }));
  const mayChange = view && (view.shared ? can('manageSchema') : view.mine);
  async function act(work: () => Promise<unknown>, done: string) {
    try {
      await work();
      reload();
      announce(done);
    } catch (cause) {
      announce(messageOf(cause));
    }
  }
  const worth = isNarrowed(query) || !!query.sort || !!query.state;
  return (
    <>
      <Menu label={<><Icon path={VIEWS} /> {view ? <span>{view.name}{changed && ' *'}</span> : <span class="wide-only">Views</span>}</>} aria-label={view ? `View: ${view.name}` : 'Views'}>
        {views.length ? <p class="menu-title">Views</p> : <p class="menu-title">Keep a search with its filters and columns under a name.</p>}
        {views.map((v) => (
          <button type="button" key={v.id} aria-current={v.id === active || undefined} onClick={() => open(v)}>
            <span>{v.name}</span>{v.shared && <small>shared</small>}{v.id === active && <Icon path={CHECK} />}
          </button>
        ))}
        {(view || worth) && <hr />}
        {view && <button type="button" onClick={close}>Show everything again</button>}
        {view && changed && mayChange && <button type="button" onClick={() => void act(() => patchView(view.id, { query: now }), `“${view.name}” now shows this.`)}>Save the changes to “{view.name}”</button>}
        {(worth || changed || !views.length) && <button type="button" onClick={() => name('new')}>Save this as a view</button>}
        {view && mayChange && <button type="button" onClick={() => name(view)}>Rename</button>}
        {view && mayChange && <button type="button" class="danger" onClick={() => void act(async () => {
          await deleteView(view.id);
          close();
        }, `The view “${view.name}” was deleted. Its items are still there.`)}>Delete the view</button>}
      </Menu>
      {naming && (
        <NameView
          view={naming === 'new' ? undefined : naming} close={() => name(undefined)}
          save={async (called, shared) => {
            const saved = naming === 'new'
              ? await createView(collection.id, { name: called, shared, query: now })
              : await patchView(naming.id, { name: called, shared });
            reload();
            mark(saved.id);
            announce(`The view “${saved.name}” is saved.`);
          }}
        />
      )}
    </>
  );
}

const sorted = (query: object) => Object.entries(query).filter(([, value]) => value !== undefined && value !== '').sort(([a], [b]) => a.localeCompare(b));

function NameView({ view, close, save }: { view?: View; close: () => void; save: (name: string, shared: boolean) => Promise<void> }) {
  const [name, setName] = useState(view?.name ?? '');
  const [shared, share] = useState(view?.shared ?? false);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const { mayClose, done } = useUnsaved(name.trim() !== (view?.name ?? ''));
  return (
    <Dialog title={view ? 'Rename the view' : 'Save this view'} onDismiss={() => !busy && mayClose() && close()}>
      <form class="stack" onSubmit={async (event) => {
        event.preventDefault();
        wait(true);
        errors.clear();
        try {
          await save(name.trim(), shared);
          done();
          close();
        } catch (cause) {
          errors.fail(cause);
          wait(false);
        }
      }}>
        <label>
          Name
          <Input required autofocus maxLength={64} value={name} disabled={busy} placeholder="Waiting for pictures" onInput={(e) => setName(e.currentTarget.value)} {...errors.at('name')} />
          {errors.note('name')}
        </label>
        {can('manageSchema') && (
          <label class="check">
            <input type="checkbox" checked={shared} disabled={busy} onChange={(e) => share(e.currentTarget.checked)} />
            <span>Everybody in the team sees it</span>
          </label>
        )}
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={() => mayClose() && close()}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={busy || !name.trim()}>{busy ? 'Saving…' : 'Save view'}</Button>
        </div>
      </form>
    </Dialog>
  );
}
