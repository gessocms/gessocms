import { useState } from 'preact/hooks';
import { Button } from '../ui/controls';
import { t } from '../words';

/** Where people come back to change the site. Nothing on the public pages leads there. */
export const editorAddress = () => location.origin + '/editor/';

/** The address of the editor with a button that copies it. */
export function EditorAddress({ label }: { label: string }) {
  const [said, say] = useState('');
  const copy = () => navigator.clipboard.writeText(editorAddress()).then(
    () => say(t('pages.EditorAddress.copied')),
    () => say(t('pages.EditorAddress.select_it_and_copy_it')),
  );
  return <p class="editor-address">{label} <code>{editorAddress()}</code>{' '}
    <Button variant="ghost" aria-label={t('pages.EditorAddress.copy_the_address')} onClick={copy}>{t('pages.EditorAddress.copy')}</Button>{' '}
    <span role="status">{said}</span>
  </p>;
}
