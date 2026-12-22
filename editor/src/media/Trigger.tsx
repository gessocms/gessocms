import { useState } from 'preact/hooks';
import { loadMediaPicker } from './load';

type Picker = typeof import('./MediaPicker');

/**
 * The only media code in the initial bundle: a button that loads the picker
 * (assets/media.js) by URL the first time it is clicked, the same way main.tsx
 * loads the sign-in entry.
 */
export function MediaButton() {
  const [Open, setOpen] = useState<Picker['MediaPicker'] | null>(null);
  const show = () => loadMediaPicker().then((m) => setOpen(() => m.MediaPicker), () => {});
  return (
    <>
      <button type="button" class="icon-btn" title="Media library" onClick={show}>
        Media
      </button>
      {Open && <Open onClose={() => setOpen(null)} />}
    </>
  );
}
