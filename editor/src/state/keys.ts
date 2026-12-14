import { isDocUndoTarget } from './history';

/** Ctrl/Cmd+Z and Shift+Z. Shell inlines this so undo works before edit.js loads. */
export function handleDocZ(e: KeyboardEvent, actions: { undo(): void; redo(): void }): boolean {
  if (!(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== 'z') return false;
  e.preventDefault();
  e.shiftKey ? actions.redo() : actions.undo();
  return true;
}

export function handleDocKey(e: KeyboardEvent, actions: { undo(): void; redo(): void }): boolean {
  if (!(e.metaKey || e.ctrlKey) || !isDocUndoTarget(e.target)) return false;
  const k = e.key.toLowerCase();
  if (k !== 'z' && (k !== 'y' || e.shiftKey)) return false;
  e.preventDefault();
  if (k === 'y' || e.shiftKey) actions.redo();
  else actions.undo();
  return true;
}
