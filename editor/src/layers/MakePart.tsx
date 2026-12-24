import { useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { host } from '../panels/design/host';
import { toPart } from '../parts/ops';
import { createPart } from '../parts/parts';
import type { Node } from '../state';
import { Button, Dialog, Input } from '../ui/controls';

/** Store a section of the page as a shared part. The page uses the part from then on. */
export function MakePart({ siteId, node, close }: { siteId: string; node: Node; close: () => void }) {
  const [name, setName] = useState('');
  const [busy, wait] = useState(false);
  const [problem, tell] = useState('');
  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    wait(true);
    tell('');
    try {
      const { store, findNode } = host();
      // Somebody may have gone on editing while the name was asked for.
      const now = store.getState().page;
      const stored = now && findNode(now.root, node.id);
      if (!stored) throw new Error('This section is not on the page any more.');
      const part = await createPart(siteId, name.trim(), stored);
      const { patch, id } = toPart(store.getState().page!.root, node.id, part);
      store.apply(patch);
      store.select(id);
      close();
    } catch (cause) {
      tell(messageOf(cause));
      wait(false);
    }
  }
  return (
    <Dialog title="Make a shared part" onDismiss={() => busy || close()}>
      <form onSubmit={submit}>
        <p>This section can then stand on several pages. Editing it changes all of them once it is published. Undo takes it back on this page.</p>
        <label>
          Name
          <Input autoFocus required maxLength={60} value={name} disabled={busy} placeholder="Call to action" onInput={(e) => setName(e.currentTarget.value)} />
        </label>
        {problem && <p role="alert">{problem}</p>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>Cancel</Button>
          <Button variant="primary" type="submit" disabled={busy || !name.trim()}>{busy ? 'Creating…' : 'Make a shared part'}</Button>
        </div>
      </form>
    </Dialog>
  );
}
