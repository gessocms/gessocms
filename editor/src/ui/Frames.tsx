import { useState } from 'preact/hooks';
import './frames.css';

/** A page as it will be. `src` is an address of the editor's own API. */
export interface Shown { name: string; src: string }

/** Pages with a change that nobody has made yet, one at a time. Nothing runs in them. */
export function Frames({ frames, label, turn = 0 }: { frames: Shown[]; label: string; /** Another one loads them again. */ turn?: number }) {
  const [at, show] = useState('');
  const now = frames.find(({ name }) => name === at) ?? frames[0];
  if (!now) return null;
  return (
    <>
      {frames.length > 1 && (
        <div class="view-toggle" role="group" aria-label={label}>
          {frames.map(({ name }) => <button type="button" key={name} aria-pressed={now.name === name} onClick={() => show(name)}>{name}</button>)}
        </div>
      )}
      <iframe key={now.src + turn} sandbox="" class="shown-page" title={frames.length > 1 ? now.name : `${label}: ${now.name}`} src={now.src + '#gesso-changed'} />
    </>
  );
}
