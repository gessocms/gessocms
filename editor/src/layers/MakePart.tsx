import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { host } from '../panels/design/host';
import { toPart } from '../parts/ops';
import { createPart } from '../parts/parts';
import type { Node } from '../state';
import { Button, Dialog, Input } from '../ui/controls';
import { t } from '../words';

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
      if (!stored) throw new Error(t('layers.MakePart.this_section_is_not_on'));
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
    <Dialog class="make-part" title={t('layers.MakePart.make_a_shared_part')} onDismiss={() => busy || close()}>
      <form onSubmit={submit}>
        <p>{t('layers.MakePart.this_section_can_then_stand')}</p>
        <label>
          {t('layers.MakePart.name')}
          <Input autoFocus required maxLength={60} value={name} disabled={busy} placeholder={t('layers.MakePart.call_to_action')} onInput={(e) => setName(e.currentTarget.value)} />
        </label>
        {problem && <p role="alert">{problem}</p>}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={close}>{t('layers.MakePart.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={busy || !name.trim()}>{busy ? t('layers.MakePart.creating') : t('layers.MakePart.make_a_shared_part')}</Button>
        </div>
      </form>
    </Dialog>
  );
}
