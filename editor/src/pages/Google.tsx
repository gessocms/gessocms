import { useState } from 'preact/hooks';
import { Dialog } from '../ui/controls';
import { useUnsavedInside } from '../ui/unsaved';
import { publish } from '../words/publish';
import { Metadata } from './Metadata';

/** How a page looks in Google and when somebody shares it. */
export function Google({ id, writer, saved, close }: { id: string; writer: boolean; saved: () => void; close: () => void }) {
  const [busy, wait] = useState(false);
  const { mayClose } = useUnsavedInside();
  return (
    <Dialog class="page-google" title={publish.google} onDismiss={() => void (!busy && mayClose() && close())}>
      <Metadata id={id} writer={writer} onSaved={saved} onBusy={wait} />
    </Dialog>
  );
}
