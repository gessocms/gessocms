import { isDocUndoTarget } from './history';

export function handleDocKey(e: KeyboardEvent, actions: { undo(): void; redo(): void }): boolean {
  if (!(e.metaKey || e.ctrlKey) || !isDocUndoTarget(e.target)) return false;
  const k = e.key.toLowerCase();
  if (k !== 'z' && (k !== 'y' || e.shiftKey)) return false;
  e.preventDefault();
  if (k === 'y' || e.shiftKey) actions.redo();
  else actions.undo();
  return true;
}
